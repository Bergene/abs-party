/** 32 random hex digits. crypto.randomUUID() only exists on HTTPS and localhost, this works everywhere. */
export function randomId() {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, '0')).join('')
}
