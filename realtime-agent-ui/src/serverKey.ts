// The key for a server of the user's own, as the setup and Settings take it. It is for the server whose
// address stood in the form while it was typed, and for no other; left empty, the server is asked without one.
import { useRef, useState } from "react";

/** An address as it is typed; null while it is none. */
export const urlOf = (address: string): URL | null => {
  try {
    return new URL(address.trim());
  } catch {
    return null;
  }
};

/** The server at an address, whatever the path; one that is no address yet stands for itself. */
export const serverOf = (address: string): string => urlOf(address)?.host || address.trim();

/** Whether what is sent to an address can be read on its way: it leaves this computer, and not by https. */
export const isOpen = (address: string): boolean => {
  const url = urlOf(address);
  return url?.protocol === "http:" && !/^(localhost|127\..*|\[::1\])$/.test(url.hostname);
};

export interface ServerKey {
  /** What is typed; undefined for nothing, as a request leaves it out. */
  key: string | undefined;
  /** For its field. */
  input: Pick<React.ComponentProps<"input">, "type" | "ref" | "value" | "onChange" | "autoComplete" | "spellCheck">;
  /** The server the key was typed for that has just gone with it, until the user is at its field again. */
  gone: string | null;
  /** The user is done with the address: a key typed for another server goes. */
  leaveAddress: () => void;
  /** The app found out how the address goes on: it is the same server, and the key is still its own. */
  follow: (address: string) => void;
  /** Before anything is sent. False once, with the field in focus, when the key has gone with its server: what
   * is sent then goes neither with the wrong key nor without one, as if that had been meant. */
  isReady: () => boolean;
}

export const useServerKey = (address: string, onType: () => void): ServerKey => {
  const [typed, setTyped] = useState("");
  const field = useRef<HTMLInputElement>(null);
  const typedFor = useRef("");
  const [gone, setGone] = useState<string | null>(null);
  /** It went, and nothing was to be sent since: a press of a button leaves the address too. */
  const justGone = useRef(false);
  const leaveAddress = () => {
    const server = serverOf(address);
    // One that was typed before any address is for the first that comes.
    typedFor.current ||= server;
    if (!typed || typedFor.current === server) return;
    setTyped("");
    setGone(typedFor.current);
    justGone.current = true;
  };
  return {
    gone,
    key: typed.trim() || undefined,
    input: {
      type: "password",
      ref: field,
      value: typed,
      onChange: (e) => {
        [typedFor.current, justGone.current] = [serverOf(address), false];
        setGone(null);
        setTyped(e.target.value);
        onType();
      },
      autoComplete: "off",
      spellCheck: false,
    },
    leaveAddress,
    follow: (next) => void (typedFor.current = serverOf(next)),
    isReady: () => {
      leaveAddress();
      if (!justGone.current) return true;
      justGone.current = false;
      field.current?.focus();
      return false;
    },
  };
};
