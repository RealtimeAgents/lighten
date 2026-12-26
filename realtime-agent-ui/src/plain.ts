// What a model writes to the user is shown as plain text, on the card, in History and where it is
// copied to: the marks of Markdown for bold and for headings, which nothing here draws, go.
export const plain = (words: string): string =>
  words.replace(/^[ \t]{0,3}#{1,6}[ \t]+(?=\S)/gm, "").replace(/\*\*(?=[^\s*])([^*]*[^\s*])\*\*/g, "$1");
