// Small choices that are remembered on this PC. Blocked or damaged storage only means the usual look.
export function read(key: string): string {
  try {
    return localStorage.getItem(key) ?? "";
  } catch {
    return "";
  }
}

export function write(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {
    // It is just forgotten next time.
  }
}
