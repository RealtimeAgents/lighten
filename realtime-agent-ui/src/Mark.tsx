// The app's mark, a lightning bolt with a face. Its drawings are in brand/, and brand/make.py makes
// the app icons, the menu bar's picture and brand/mark.svg from them.

import mark from "./brand/mark.svg";
import menubar from "./brand/menubar.svg?raw";

/** The bolt on its blue tile, `size` pixels square. */
export const Mark = ({ size }: { size: number }) => <img src={mark} alt="" width={size} height={size} />;

/** The bolt alone, in the text's colour, as the menu bar shows it. */
export const Bolt = ({ size }: { size: number }) => (
  <span
    aria-hidden="true"
    className="inline-block align-[-0.1em]"
    style={{ width: size, height: size }}
    dangerouslySetInnerHTML={{ __html: menubar }}
  />
);
