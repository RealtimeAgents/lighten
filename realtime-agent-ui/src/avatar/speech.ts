// How long words stay in the avatar's balloon, which is Live's: what its model says and why it
// stopped. What a task says, asks and ends with is on the panel under her (card.html).

/** How long a text stays: long enough to read, never long. */
export const speechMs = (text: string): number => Math.min(12_000, Math.max(3000, 2500 + text.length * 60));
