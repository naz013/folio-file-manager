mod about;
#[cfg(any(target_os = "macos", test))]
mod app_menu;
mod archive_view;
mod bin;
mod checksum;
mod civil;
mod cleanup;
#[cfg(test)]
mod cleanup_corpus;
mod cleanup_temp;
mod commands;
mod compare;
mod crash;
mod default_manager;
mod fs;
mod fs_details;
mod git;
mod history;
mod imageinfo;
mod journal;
mod launch;
#[cfg_attr(
    not(windows),
    allow(
        dead_code,
        reason = "the volume reader runs only on Windows; its parser is tested everywhere"
    )
)]
mod mft;
mod native_tags;
mod ops;
mod perf;
mod platform;
mod plugin_digest;
mod plugins;
mod preview;
mod queue;
mod scan;
mod search;
mod session;
mod shelf;
mod slow;
mod smart;
mod tag_sync;
mod tags;
mod thumbs;
mod watch;
mod window;
mod workspaces;

use std::sync::Arc;
use tauri::{Emitter, Manager, WindowEvent};

/// Opens the undo journal. A file that can't be opened (damaged, say) is put aside and a
/// new journal started, so one bad file doesn't stop the app from starting.
fn open_journal(file: Option<&std::path::Path>) -> rusqlite::Result<journal::Journal> {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    match journal::Journal::open(file) {
        // Only a file that is not a usable journal is replaced; a busy or unwritable
        // one is left alone and the error stops the start.
        Err(rusqlite::Error::SqliteFailure(failure, _))
            if matches!(failure.code, DatabaseCorrupt | NotADatabase) && file.is_some() =>
        {
            let file = file.unwrap_or_else(|| std::path::Path::new(""));
            eprintln!("the undo journal is damaged; starting a new one");
            let stamp = journal::unix_now();
            // Kept, with anything SQLite left beside it, under a name that is never reused.
            for suffix in ["", "-journal", "-wal", "-shm"] {
                let mut from = file.as_os_str().to_owned();
                from.push(suffix);
                let mut to = file.as_os_str().to_owned();
                to.push(format!("{suffix}.damaged-{stamp}"));
                let _ = std::fs::rename(from, to);
            }
            journal::Journal::open(Some(file))
        }
        other => other,
    }
}

/// Opens the tag index in the app data directory.
fn manage_tags(app: &tauri::App) {
    let file = app
        .path()
        .app_data_dir()
        .ok()
        .map(|d| d.join("tags.sqlite"));
    app.manage(tags::Tags::open_or_memory(file.as_deref()));
}

/// Opens the tag index, clipboard shelf, size cache, and saved workspaces, which live beside
/// the session and journal.
fn manage_stores(app: &tauri::App) {
    manage_tags(app);
    manage_shelf(app);
    manage_scanner(app);
    manage_workspaces(app);
    manage_history(app);
}

/// Opens the navigation history database in the app data directory.
fn manage_history(app: &tauri::App) {
    let file = app
        .path()
        .app_data_dir()
        .ok()
        .map(|d| d.join("history.sqlite"));
    let history = history::History::open(file.as_deref()).unwrap_or_else(|e| {
        eprintln!("the navigation history can't be opened ({e}); it won't be kept");
        history::History::open(None).expect("an in-memory history opens")
    });
    app.manage(history);
}

/// Opens the size cache in the app data directory. Without it sizes are just not kept
/// between runs.
fn manage_scanner(app: &tauri::App) {
    let file = app
        .path()
        .app_data_dir()
        .ok()
        .map(|d| d.join("scan.sqlite"));
    let scanner = scan::Scanner::open(file.as_deref()).unwrap_or_else(|e| {
        eprintln!("the size cache can't be opened ({e}); sizes won't be kept");
        scan::Scanner::open(None).expect("an in-memory cache opens")
    });
    app.manage(scanner);
    // Roots scanned in an earlier run are watched again, off the start-up path.
    let handle = app.handle().clone();
    std::thread::spawn(move || handle.state::<scan::Scanner>().resume_watching());
}

/// Opens the clipboard shelf in the app data directory. Like tags, a shelf that can't be
/// opened is not worth stopping for: it just isn't kept.
fn manage_shelf(app: &tauri::App) {
    let file = app
        .path()
        .app_data_dir()
        .ok()
        .map(|d| d.join("shelf.sqlite"));
    let shelf = shelf::Shelf::open(file.as_deref()).unwrap_or_else(|e| {
        eprintln!("the shelf can't be opened ({e}); it won't be kept");
        shelf::Shelf::open(None).expect("an in-memory shelf opens")
    });
    app.manage(shelf);
}

/// Opens saved workspaces in the app data directory. Like tags and the shelf, a store that
/// can't be opened is not worth stopping for: workspaces just aren't kept.
fn manage_workspaces(app: &tauri::App) {
    let file = app
        .path()
        .app_data_dir()
        .ok()
        .map(|d| d.join("workspaces.sqlite"));
    let workspaces = workspaces::Workspaces::open(file.as_deref()).unwrap_or_else(|e| {
        eprintln!("saved workspaces can't be opened ({e}); they won't be kept");
        workspaces::Workspaces::open(None).expect("an in-memory workspace store opens")
    });
    app.manage(workspaces);
}

/// The custom URL schemes the webview loads files through.
trait Protocols {
    fn with_protocols(self) -> Self;
}

impl<R: tauri::Runtime> Protocols for tauri::Builder<R> {
    fn with_protocols(self) -> Self {
        self.register_asynchronous_uri_scheme_protocol(
            preview::SCHEME,
            |ctx, request, responder| {
                let app = ctx.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    // Read in the preview lane, with a limit: a file on a share that has gone
                    // away must not hold the window's media waiting for ever.
                    let answer = slow::PREVIEWS
                        .within(slow::PREVIEW, move || {
                            let current = app.state::<preview::Current>();
                            preview::handle(&current, &request)
                        })
                        .await
                        .unwrap_or_else(|| {
                            preview::status(tauri::http::StatusCode::GATEWAY_TIMEOUT)
                        });
                    responder.respond(answer);
                });
            },
        )
        .register_uri_scheme_protocol(plugins::SCHEME, |ctx, request| {
            ctx.app_handle()
                .try_state::<plugins::PluginsDir>()
                .map_or_else(plugins::not_found, |dir| plugins::handle(&dir, &request))
        })
        .register_asynchronous_uri_scheme_protocol(
            thumbs::SCHEME,
            |_ctx, request, responder| {
                tauri::async_runtime::spawn(async move {
                    responder.respond(thumbs::handle(request).await);
                });
            },
        )
    }
}

/// Runs the elevated fast-scan helper when Folio was started as one (ADR 0004), and returns the
/// exit code; `None` for a normal start. Called before anything else, so the helper opens no
/// window and touches no settings.
pub fn helper_entry() -> Option<i32> {
    #[cfg(windows)]
    {
        mft::helper::run_if_requested()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Starts the app and blocks until the last window closes.
///
/// # Panics
/// If the Tauri runtime fails to start; there is nothing to recover to.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
#[expect(
    clippy::too_many_lines,
    reason = "the list of commands handed to Tauri grows with every feature"
)]
pub fn run() {
    perf::mark_start();
    let builder = tauri::Builder::default();
    // First, so a second start hands its folders over before anything else is set up.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
        launch::deliver(
            app,
            launch::folders_from_args(args.into_iter().skip(1).map(Into::into)),
        );
    }));
    builder
        .plugin(tauri_plugin_opener::init())
        .manage(launch::Pending::new(launch::folders_from_args(
            std::env::args_os().skip(1),
        )))
        .manage(watch::DirWatcher::default())
        .manage(preview::Current::default())
        .manage(commands::Measuring::default())
        .manage(commands::Hashing::default())
        .manage(commands::Searching::default())
        .manage(commands::Comparing::default())
        .manage(commands::SmartWalks::default())
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app_menu::install(app)?;
            #[cfg(desktop)]
            app.handle()
                .plugin(tauri_plugin_updater::Builder::new().build())?;
            let file = app
                .path()
                .app_data_dir()
                .ok()
                .map(|d| d.join("session.json"));
            let (session, extra) = session::Session::load(file);
            app.manage(session);
            app.manage(queue::Queue::start(app.handle()));
            let journal_file = app
                .path()
                .app_data_dir()
                .ok()
                .map(|d| d.join("journal.sqlite"));
            // Without a journal nothing could be undone, and operations are refused, so
            // a journal that can't open is a failed start.
            app.manage(open_journal(journal_file.as_deref())?);
            manage_stores(app);
            app.manage(plugins::PluginsDir::new(
                app.path().app_data_dir().ok().map(|d| d.join("plugins")),
                app.path().resource_dir().ok().map(|d| d.join("plugins")),
            ));
            // Always managed, so the commands never meet missing state; without an app
            // data folder the files simply fail to write.
            let dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("folio"))
                .join("crash");
            crash::init(&dir);
            app.manage(commands::CrashDir(dir));
            // The main window comes from tauri.conf.json, hidden until it is back where
            // it was. Other saved windows open in the background so they don't hold up
            // the main window's start.
            if let Some(main) = app.get_webview_window(session::MAIN_LABEL) {
                let saved = app
                    .state::<session::Session>()
                    .geometry(session::MAIN_LABEL);
                window::restore(&main, saved)?;
            }
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                for label in extra {
                    let place = handle
                        .state::<session::Session>()
                        .geometry(&label)
                        .map_or(window::Place::Default, window::Place::Saved);
                    if let Err(e) = window::open(&handle, &label, &place) {
                        eprintln!("restoring window {label} failed: {e}");
                        handle.state::<session::Session>().close(&label);
                    }
                }
            });
            // Keeps the setting pointing at this program if it was moved or updated.
            std::thread::spawn(default_manager::refresh);
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                // Closing would stop the window's copies and moves half way.
                let working = window
                    .try_state::<Arc<queue::Queue>>()
                    .is_some_and(|q| q.has_active(window.label()));
                if working {
                    api.prevent_close();
                    let _ = window.emit("queue-close-blocked", ());
                    return;
                }
                let session = window.state::<session::Session>();
                window::settle(window);
                session.close(window.label());
                // The last window's place is kept, and may still be waiting to be saved.
                session.flush();
            }
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => window::track(window),
            WindowEvent::Destroyed => {
                window.state::<watch::DirWatcher>().unwatch(window.label());
                window
                    .state::<commands::Hashing>()
                    .cancel_window(window.label());
                window
                    .state::<commands::Comparing>()
                    .cancel_window(window.label());
            }
            _ => {}
        })
        .with_protocols()
        .invoke_handler(tauri::generate_handler![
            commands::list_dir,
            commands::home_dir,
            commands::watch_dir,
            commands::window_tabs,
            commands::save_tabs,
            commands::open_window,
            commands::open_path,
            commands::start_drag,
            commands::modifier_keys,
            commands::preview_allow,
            commands::tag_list,
            commands::tag_store_error,
            commands::tag_create,
            commands::tag_delete,
            commands::tag_rename,
            commands::tag_recolor,
            commands::tag_toggle,
            commands::tags_export,
            commands::tags_import,
            commands::tag_files,
            commands::app_info,
            commands::smart_list,
            commands::smart_save,
            commands::smart_delete,
            commands::smart_open,
            commands::clipboard_mirror,
            commands::clipboard_has_files,
            commands::clipboard_take,
            commands::shelf_list,
            commands::shelf_add,
            commands::shelf_set_mode,
            commands::shelf_remove,
            commands::shelf_clear,
            commands::workspace_list,
            commands::workspace_save,
            commands::workspace_update,
            commands::workspace_rename,
            commands::workspace_delete,
            commands::workspace_resolve,
            commands::history_record,
            commands::history_top,
            commands::history_clear,
            commands::git_status,
            commands::inspect_entry,
            commands::set_entry_permissions,
            commands::tags_in_dir,
            commands::read_text_preview,
            commands::read_text_range,
            commands::read_bytes_range,
            commands::read_sibling_image,
            commands::read_image_info,
            commands::list_archive,
            commands::show_context_menu,
            commands::trash_paths,
            commands::rename_path,
            commands::check_renames,
            commands::rename_many,
            commands::create_folder,
            commands::create_file,
            commands::open_terminal,
            commands::default_manager_state,
            commands::default_manager_set,
            commands::launch_folders,
            commands::copy_paths,
            commands::move_paths,
            commands::find_conflicts,
            commands::queue_pause,
            commands::queue_resume,
            commands::queue_cancel,
            commands::queue_dismiss,
            commands::queue_jobs,
            commands::undo,
            commands::redo,
            commands::undo_state,
            commands::perf_config,
            commands::perf_report,
            commands::bin_list,
            commands::bin_sizes,
            commands::bin_restore,
            commands::bin_purge,
            commands::scan_start,
            commands::plugins_list,
            commands::plugins_pin,
            commands::plugins_folder,
            commands::scan_cancel,
            commands::scan_children,
            commands::scan_large,
            commands::cleanup_large_old,
            commands::cleanup_old_downloads,
            commands::cleanup_trash,
            commands::cleanup_partials,
            commands::cleanup_trash_partials,
            commands::cleanup_temp,
            commands::cleanup_trash_temp,
            commands::cleanup_duplicates,
            commands::cleanup_duplicates_cancel,
            commands::cleanup_trash_duplicates,
            commands::scan_running,
            commands::scan_size,
            commands::measure_dir,
            commands::measure_cancel,
            commands::checksum,
            commands::checksum_cancel,
            commands::search_dir,
            commands::search_cancel,
            commands::compare_dirs,
            commands::compare_cancel,
            commands::compare_conflicts,
            commands::compare_copy,
            commands::scan_roots,
            commands::scan_categories,
            commands::list_drives,
            commands::eject_drive,
            commands::crash_state,
            commands::crash_set,
            commands::crash_clear,
            commands::logs_open,
            commands::image_edit,
            commands::image_estimate,
            commands::pdf_merge,
            commands::pdf_compress,
            commands::zip_compress,
            commands::zip_extract,
            commands::update_gate,
            commands::update_restart,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| match event {
            tauri::RunEvent::Exit => {
                if let Some(dir) = app.try_state::<commands::CrashDir>() {
                    crash::end_session(&dir.0);
                }
            }
            // macOS hands a folder opened with Folio over as an event, not an argument.
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Opened { urls } => {
                let args = urls.iter().map(|u| std::ffi::OsString::from(u.as_str()));
                launch::deliver(app, launch::folders_from_args(args));
            }
            _ => {}
        });
}
