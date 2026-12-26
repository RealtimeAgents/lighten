// The text of a question before an action, with nothing in it left unseen: the user agrees to
// what they can see. A line break, a tab and any other character that shows as nothing gets a
// mark. The app's own prompt follows the same rule (realtime-agent-mac Overlay/Visible.swift); that
// prompt cuts a long text short and says so, the card scrolls. What is typed or sent stays as it is.

/** Letters that join, or stack on, the next one unless a joiner says otherwise. */
const JOINING =
  "\\p{scx=Arab}\\p{scx=Syrc}\\p{scx=Mong}\\p{scx=Nkoo}\\p{scx=Deva}\\p{scx=Beng}\\p{scx=Guru}\\p{scx=Gujr}\\p{scx=Orya}\\p{scx=Taml}\\p{scx=Telu}\\p{scx=Knda}\\p{scx=Mlym}\\p{scx=Sinh}\\p{scx=Khmr}\\p{scx=Mymr}";
const RIGHT_TO_LEFT = "\\p{scx=Hebr}\\p{scx=Arab}\\p{scx=Syrc}\\p{scx=Thaa}\\p{scx=Nkoo}";

/** Where a character that shows as nothing is part of ordinary writing. */
const ORDINARY = [
  // Emoji joined into one, in color, in a key cap, and a flag spelled out in tags (Scotland's).
  "(?<=\\p{Extended_Pictographic}[\u{FE0F}\\p{Emoji_Modifier}]?)\u{200D}(?=\\p{Extended_Pictographic})",
  "(?<=\\p{Extended_Pictographic})[\u{FE0E}\u{FE0F}]",
  "(?<=[0-9#*])\u{FE0F}(?=\u{20E3})",
  "(?<=\u{1F3F4})[\u{E0030}-\u{E0039}\u{E0061}-\u{E007A}]{3,6}\u{E007F}",
  // The variant of a character.
  "(?<=[\\p{scx=Hani}\\p{scx=Mymr}])[\u{FE00}-\u{FE0F}\u{E0100}-\u{E01EF}]",
  "(?<=\\p{scx=Mong})(?<!\\p{P})[\u{180B}-\u{180F}]",
  `(?<=[${JOINING}])(?<!\\p{P})[\u{200C}\u{200D}]`,
  // Where a line may break in writing without spaces.
  "(?<=[\\p{scx=Khmr}\\p{scx=Thai}\\p{scx=Laoo}\\p{scx=Mymr}])\u{200B}",
  // The side a mark beside right-to-left words is on.
  `(?<=[${RIGHT_TO_LEFT}][\\p{P}\\p{Zs}]{0,3})[\u{200E}\u{200F}\u{061C}]|[\u{200E}\u{200F}\u{061C}](?=[${RIGHT_TO_LEFT}])`,
];

/** Group 1 is a character to mark; a match without it is ordinary. */
const UNSEEN = new RegExp(
  `${ORDINARY.join("|")}|(\r\n|[\\p{Cc}\\p{Zl}\\p{Zp}\\p{Default_Ignorable_Code_Point}\u{FFF9}-\u{FFFB}])`,
  "gu",
);

const mark = (unseen: string): string => {
  if (/^[\n-\r\u0085\u2028\u2029]/.test(unseen)) return "↵ ";
  if (unseen === "\t") return "⇥";
  return `[U+${unseen.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}]`;
};

const characters = new Intl.Segmenter(undefined, { granularity: "grapheme" });

/** The text as it is shown, one part for each of its characters. */
const parts = (text: string): string[] => {
  const all: string[] = [];
  let from = 0;
  const plain = (to: number) => {
    for (const { segment } of characters.segment(text.slice(from, to))) all.push(segment);
  };
  for (const match of text.matchAll(UNSEEN)) {
    if (match[1] === undefined) continue;
    plain(match.index);
    all.push(mark(match[1]));
    from = match.index + match[1].length;
  }
  plain(text.length);
  return all;
};

/** The whole text, for a list. */
export const visible = (text: string): string => parts(text).join("");
