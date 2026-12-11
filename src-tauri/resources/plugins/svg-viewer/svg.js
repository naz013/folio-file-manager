"use strict";
// What the SVG viewer needs to know that doesn't touch the page: decoding a file's bytes, reading
// the size an SVG declares, building the data address its picture is drawn from, and the zoom maths.
// The picture is an <img> of a data: address, so nothing inside the file ever runs or loads.
(function (root) {
  const MIN_SCALE = 0.02;
  const MAX_SCALE = 64;

  /** The text of an SVG's bytes: UTF-8, or UTF-16 when it starts with that byte order mark. */
  function decode(bytes) {
    let label = "utf-8";
    if (bytes.length >= 2 && bytes[0] === 0xff && bytes[1] === 0xfe) label = "utf-16le";
    else if (bytes.length >= 2 && bytes[0] === 0xfe && bytes[1] === 0xff) label = "utf-16be";
    const text = new TextDecoder(label).decode(bytes);
    return text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
  }

  /** Base64 of bytes, in chunks so a large file doesn't overflow the argument limit. */
  function base64(bytes) {
    let s = "";
    for (let i = 0; i < bytes.length; i += 0x8000) {
      s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    }
    return btoa(s);
  }

  /** The address a picture is drawn from. Never a link to anything outside the file. */
  function dataUrl(bytes) {
    return `data:image/svg+xml;base64,${base64(bytes)}`;
  }

  /** A length as written (`24`, `24px`, `1.5in`) in pixels; null for `%`, `auto` or nothing. */
  function px(value) {
    const m = /^\s*([0-9]*\.?[0-9]+(?:e[+-]?\d+)?)\s*(px|pt|pc|mm|cm|in|em|ex)?\s*$/i.exec(
      value ?? "",
    );
    if (!m) return null;
    const n = parseFloat(m[1]);
    const unit = (m[2] ?? "px").toLowerCase();
    const per = { px: 1, pt: 4 / 3, pc: 16, mm: 96 / 25.4, cm: 96 / 2.54, in: 96, em: 16, ex: 8 };
    const out = n * per[unit];
    return Number.isFinite(out) && out > 0 ? out : null;
  }

  /**
   * What the root `<svg>` says about its size: `{ viewBox, width, height, widthPx, heightPx }`, or
   * null when there is no root element. Comments, the XML declaration, the doctype and processing
   * instructions before it are skipped.
   */
  function info(text) {
    const head = text.slice(0, 65536);
    const start = head
      .replace(/<!--[\s\S]*?-->/g, (m) => " ".repeat(m.length))
      .replace(/<!DOCTYPE[^[>]*(\[[\s\S]*?\])?\s*>/gi, (m) => " ".repeat(m.length))
      .replace(/<\?[\s\S]*?\?>/g, (m) => " ".repeat(m.length));
    const tag = /<(?:[A-Za-z_][\w.-]*:)?svg\b((?:"[^"]*"|'[^']*'|[^>"'])*)>/.exec(start);
    if (!tag) return null;
    const attr = (name) => {
      const m = new RegExp(`(?:^|\\s)${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`).exec(tag[1]);
      return m ? (m[1] ?? m[2]) : null;
    };
    let viewBox = null;
    const vb = attr("viewBox");
    if (vb !== null) {
      const parts = vb
        .trim()
        .split(/[\s,]+/)
        .map(Number);
      if (parts.length === 4 && parts.every(Number.isFinite) && parts[2] > 0 && parts[3] > 0) {
        viewBox = parts;
      }
    }
    const width = attr("width");
    const height = attr("height");
    return { viewBox, width, height, widthPx: px(width), heightPx: px(height) };
  }

  /** One line for the readout: `viewBox 0 0 24 24 · 24 × 24 px`. */
  function describe(i, natural) {
    if (!i) return "";
    const parts = [];
    if (i.viewBox) parts.push(`viewBox ${i.viewBox.join(" ")}`);
    const dim = (v) => (v === null ? "auto" : v.trim());
    if (i.width !== null || i.height !== null) {
      parts.push(`width ${dim(i.width)} · height ${dim(i.height)}`);
    }
    if (natural && natural.w && natural.h) {
      parts.push(`drawn at ${Math.round(natural.w)} × ${Math.round(natural.h)} px`);
    }
    return parts.join(" · ") || "No size declared";
  }

  /**
   * The size the picture is drawn at, in pixels: what the file declares; one side declared and the
   * other taken from the viewBox's ratio; the viewBox itself; else what the browser reports.
   */
  function drawnSize(i, naturalW, naturalH) {
    const vb = i && i.viewBox;
    const ratio = vb ? vb[2] / vb[3] : null;
    let w = i ? i.widthPx : null;
    let h = i ? i.heightPx : null;
    if (w !== null && h === null && ratio) h = w / ratio;
    else if (h !== null && w === null && ratio) w = h * ratio;
    else if (w === null && h === null && vb) {
      w = vb[2];
      h = vb[3];
    }
    if (!(w > 0 && h > 0)) {
      w = naturalW > 0 ? naturalW : 300;
      h = naturalH > 0 ? naturalH : 150;
    }
    return { w, h };
  }

  const clamp = (k) => Math.min(MAX_SCALE, Math.max(MIN_SCALE, k));

  /** The scale and offset that centre a `w` × `h` picture in a `vw` × `vh` view, as large as fits. */
  function fit(vw, vh, w, h, pad = 16, maxScale = 32) {
    if (!(w > 0 && h > 0 && vw > 0 && vh > 0)) return { k: 1, x: 0, y: 0 };
    const k = clamp(Math.min(maxScale, (vw - pad * 2) / w, (vh - pad * 2) / h));
    return { k, x: (vw - w * k) / 2, y: (vh - h * k) / 2 };
  }

  /** Centres a picture at scale `k`. */
  function centre(vw, vh, w, h, k) {
    return { k, x: (vw - w * k) / 2, y: (vh - h * k) / 2 };
  }

  /** Zooms by `factor` keeping the point (`cx`, `cy`) of the view where it is. */
  function zoomAt(t, factor, cx, cy) {
    const k = clamp(t.k * factor);
    const f = k / t.k;
    return { k, x: cx - (cx - t.x) * f, y: cy - (cy - t.y) * f };
  }

  root.Svg = {
    decode,
    base64,
    dataUrl,
    px,
    info,
    describe,
    drawnSize,
    fit,
    centre,
    zoomAt,
    MIN_SCALE,
    MAX_SCALE,
  };
})(typeof globalThis !== "undefined" ? globalThis : window);
