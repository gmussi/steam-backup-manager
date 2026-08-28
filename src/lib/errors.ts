/**
 * Normalizes a caught value (from a `catch` clause, which may be anything in
 * JS/TS) into a human-readable message: an `Error`'s `.message`, or its
 * `String()` conversion otherwise.
 */
export function errorMessageOf(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}
