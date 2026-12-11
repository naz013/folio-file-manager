/** Reading the hash a person pasted, and telling whether it is the file's. */

export type Algorithm = "sha256" | "sha1" | "md5";

export const ALGORITHM_NAMES: Record<Algorithm, string> = {
  sha256: "SHA-256",
  sha1: "SHA-1",
  md5: "MD5",
};

/** What `checksum` answers: lowercase hex; the older two only when they were asked for. */
export interface Digests {
  sha256: string;
  sha1: string | null;
  md5: string | null;
}

/** The three kinds differ in length, so the length of a hash says which it is. */
const BY_LENGTH: Record<number, Algorithm> = { 64: "sha256", 40: "sha1", 32: "md5" };

export interface Pasted {
  algorithm: Algorithm;
  hex: string;
}

/**
 * The hash in what was pasted, or null if there is none. Takes it bare, as download pages show
 * it, as a line of a `.sha256` file (`hash  name`, `SHA256 (name) = hash`) or after a label
 * (`sha256:hash`). A line holding two different hashes is not guessed between.
 */
export function pastedHash(text: string): Pasted | null {
  const found = new Set(
    text
      .split(/[\s:=*]+/)
      .filter((word) => /^[0-9a-f]+$/i.test(word) && word.length in BY_LENGTH)
      .map((word) => word.toLowerCase()),
  );
  if (found.size !== 1) return null;
  const [hex] = found;
  return { algorithm: BY_LENGTH[hex.length], hex };
}

/** Whether the pasted hash is the file's; null while that kind has not been computed. */
export function matches(pasted: Pasted, digests: Digests): boolean | null {
  const own = digests[pasted.algorithm];
  return own === null ? null : own === pasted.hex;
}
