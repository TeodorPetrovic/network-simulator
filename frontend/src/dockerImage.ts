/** Matches the controller's Docker image reference rule so invalid templates fail before saving. */
export function dockerImageError(image: unknown): string {
  const value = typeof image === "string" ? image : "";
  if (!value.trim()) return "Docker image is required";
  if (
    value.startsWith("-") ||
    value.length > 512 ||
    /[\u0000-\u0020\u007f\\`'"]/.test(value)
  ) {
    return "Docker image reference is invalid";
  }
  return "";
}
