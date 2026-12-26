// The bolt that greets on the first page: the same who later stands on the user's desktop
// (avatar/bolt/), as he is at rest. He waves once, and his eyes go after the pointer.
import React, { useEffect, useRef } from "react";
import { load } from "../avatar/bolt";
import type { Now } from "../avatar/figure";
import { OFF } from "../avatar/live";

const AT_REST: Now = { mood: null, paused: false, talk: "off", live: OFF, persistent: false, noticed: false, held: false };
/** He is there first, and then he waves. */
const WAVES_AFTER_MS = 700;

export const Greeter: React.FC = () => {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const stands = box.current!;
    const over = new AbortController();
    void load({ box: stands, url: "", expressions: [], tell: () => {} }).then((figure) => {
      if (over.signal.aborted) return;
      figure.show(AT_REST);
      const wave = setTimeout(() => figure.show({ ...AT_REST, noticed: true }), WAVES_AFTER_MS);
      over.signal.addEventListener("abort", () => clearTimeout(wave));
      window.addEventListener(
        "pointermove",
        (e) => {
          const { left, top } = stands.getBoundingClientRect();
          figure.look(e.clientX - left, e.clientY - top);
        },
        { signal: over.signal },
      );
    });
    return () => {
      over.abort();
      stands.replaceChildren();
    };
  }, []);
  return <div ref={box} aria-hidden="true" className="relative h-[168px] w-[clamp(150px,27vw,210px)] shrink-0 [&_.bolt]:absolute [&_.bolt]:inset-0 [&_.bolt]:size-full [&_.bolt]:overflow-visible" />;
};
