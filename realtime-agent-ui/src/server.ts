// A model on a server whose address the user gives, as the setup and Settings add one (`models.*`,
// docs/code/bridge.md): which servers are offered by their name, what is typed, and "Connect", which asks
// the server for its models, has the picked one answer, and finds out by itself whether it takes pictures.
// Nothing is saved before that, but on the user's word.
import { useEffect, useRef, useState } from "react";
import { BridgeError } from "./bridge";
import { bridge } from "./host";
import { sentences, t } from "./i18n";
import { serverOf, useServerKey, type ServerKey } from "./serverKey";
import { troubleOf, type Tried, type Trouble } from "./trouble";

/** How a server is spoken with, by the name its makers give it (`crates/model/servers.json`). */
export interface Format {
  provider: string;
  title: string;
  /** Where one usually is. */
  address?: string;
  /** An address with this in it is most likely spoken with so. */
  address_has?: string;
}

/** A server that is offered by its name. */
export interface Offered {
  id: string;
  title: string;
  /** The ways to speak with it, the usual one first. */
  providers: string[];
  address?: string;
  example?: string;
  info: string;
  own_row: boolean;
  wants_key: boolean;
  /** Its models have names of the user's own, which its list does not have: what such a name is called, and
   * what stands in the empty field. */
  own_names?: { title: string; example: string };
  /** A model there that sees and answers at once. */
  suggests?: string;
}

/** `servers` of `config.get`. */
export interface Servers {
  servers: Offered[];
  formats: Format[];
  checks: Format[];
  /** How many tokens a model is to have room for. */
  context: number;
}

export interface Draft {
  provider: string;
  address: string;
  model: string;
}

/** Up to so many models the first is picked by itself: a longer list is a whole company's. */
const FEW = 20;

export interface Server {
  draft: Draft;
  /** The ways to speak with it the user picks from; one where there is nothing to pick. */
  ways: Format[];
  own: ServerKey;
  /** What it says it has; null until it was asked, or when it does not say. */
  models: string[] | null;
  /** The picked model answered; whether it takes pictures. */
  connected: { pictures?: boolean; thinks?: boolean } | null;
  /** A model of this server that answers at once, for one that thinks long. */
  suggests?: string;
  busy: boolean;
  trouble: Trouble | null;
  /** The user types on: what was found out before is of something else. */
  change: (some: Partial<Draft>) => void;
  /** A model of the list, which is tried at once. */
  choose: (model: string) => void;
  connect: () => Promise<void>;
  /** The way out of `trouble`, and the words of its button. */
  way: { button: string; act: () => void };
  /** Saves it, once it is connected or on the user's word, and gives its name in the configuration. */
  save: () => Promise<string | null>;
  /** Something that is not the server's was wrong. */
  fail: (words: string) => void;
}

interface Start {
  servers: Servers;
  /** The one the form is for; none for one that is changed. */
  of?: Offered;
  draft: Draft;
  /** The name of the one that is changed. */
  name?: string;
  /** Whether a key is kept for the server at this address. */
  hasKey?: (address: string) => boolean;
  /** What a model of this kind has besides, for its check and for the file. */
  more?: () => object;
}

export const useServer = ({ servers, of, draft: first, name, hasKey, more }: Start): Server => {
  const [draft, setDraft] = useState(first);
  const [models, setModels] = useState<string[] | null>(null);
  /** How it is spoken with, as the app found out by asking it, where that is not as the form has it. */
  const [speaks, setSpeaks] = useState<string | null>(null);
  const [connected, setConnected] = useState<Server["connected"]>(null);
  const [busy, setBusy] = useState(false);
  const [trouble, setTrouble] = useState<Trouble | null>(null);
  /** Counts what the user did last: an answer that comes after they typed on, or left, changes nothing. */
  const turn = useRef(0);
  useEffect(() => () => void turn.current++, []);
  const forget = () => {
    turn.current++;
    setConnected(null);
    setTrouble(null);
    setBusy(false);
  };
  const own = useServerKey(draft.address, () => {
    // What it says it has, it said to another key.
    setModels(null);
    forget();
  });
  const providers = of?.providers ?? servers.formats.map((format) => format.provider);
  const ways = servers.formats.filter((format) => providers.includes(format.provider));
  const change = (some: Partial<Draft>) => {
    const next = { ...draft, ...some };
    // Its own address says how most of them are spoken with.
    const likely = some.address !== undefined && ways.find((way) => way.address_has && some.address!.toLowerCase().includes(way.address_has));
    if (likely) next.provider = likely.provider;
    if (next.address !== draft.address || next.provider !== draft.provider) {
      setModels(null);
      setSpeaks(null);
    }
    setDraft(next);
    forget();
  };

  const asked = ({ provider, address, model }: Draft, found = speaks) => ({ ...(name && { name }), provider: found ?? provider, address: address.trim(), model: model.trim(), key: own.key, ...more?.() });
  /** A model that answers at once, of a server that is spoken with so. */
  const suggested = (spoken: string) => servers.servers.find((one) => one.suggests && one.providers.includes(spoken))?.suggests;
  const failed = (tried: Tried, { address, provider }: Draft, found = speaks) => {
    const trouble = troubleOf(tried, { name: serverOf(address), by: "server", keyless: !own.key && !hasKey?.(address), context: servers.context });
    const instead = tried.kind === "thinks" && suggested(found ?? provider);
    setTrouble(instead ? { ...trouble, line: sentences(trouble.line, t("server.at_once", { name: instead })) } : trouble);
  };

  /** With the list of its models that is here, or a new one: there may be others by now. */
  const connectWith = async (typed: Draft, list = models) => {
    if (!own.isReady()) return;
    let now = typed;
    const mine = ++turn.current;
    const counts = () => mine === turn.current;
    setBusy(true);
    setConnected(null);
    setTrouble(null);
    let found = speaks;
    try {
      if (!list) {
        const { provider, address } = asked(now, null);
        const said = await bridge.call<{ models: string[]; address: string; provider: string } & Partial<Tried>>("models.served", { ...(name && { name }), provider, address, key: own.key });
        if (!counts()) return;
        // Many leave out how it goes on: the app found it.
        own.follow(said.address);
        now = { ...now, address: said.address };
        found = said.provider === now.provider ? null : said.provider;
        setSpeaks(found);
        if (said.kind && (said.kind !== "no_list" || !now.model.trim())) {
          setDraft(now);
          return failed({ ok: false, ms: 0, kind: said.kind, reason: said.reason }, now);
        }
        setModels(said.kind || of?.own_names ? null : said.models);
        if (!now.model.trim() && said.models.length <= FEW) now = { ...now, model: said.models[0] ?? "" };
        setDraft(now);
        if (!said.kind && !said.models.length && !now.model) return setTrouble({ title: t("trouble.nothing"), line: t("trouble.nothing_line"), way: "again", mayBeRight: false });
      }
      // Too many to pick one for them.
      if (!now.model.trim()) return;
      const tried = await bridge.call<Tried>("models.check", asked(now, found));
      if (!counts()) return;
      if (tried.ok) setConnected({ pictures: tried.pictures, thinks: tried.thinks });
      else failed(tried, now, found);
    } catch (e) {
      if (counts()) setTrouble({ title: e instanceof BridgeError ? e.message : String(e), line: "", way: "again", mayBeRight: false });
    } finally {
      if (counts()) setBusy(false);
    }
  };
  const connect = () => connectWith(draft, null);
  /** One that is spoken with in a way of its own, as Ollama is, has none to pick. */
  const pickable = ways.some((way) => way.provider === draft.provider) ? ways : [];
  /** The next way there is to speak with it. */
  const other = ways[(ways.findIndex((way) => way.provider === draft.provider) + 1) % ways.length];

  return {
    draft,
    ways: pickable,
    own,
    models,
    connected,
    suggests: suggested(speaks ?? draft.provider),
    busy,
    trouble,
    change,
    choose: (model) => {
      const next = { ...draft, model };
      setDraft(next);
      void connectWith(next);
    },
    connect,
    way:
      trouble?.way === "format" && ways.length > 1
        ? {
            button: t("trouble.use_format", { name: other.title }),
            act: () => {
              const next = { ...draft, provider: other.provider };
              setDraft(next);
              void connectWith(next, null);
            },
          }
        : { button: t("common.try_again"), act: () => void connect() },
    save: async () => {
      const mine = turn.current;
      try {
        const { name: saved } = await bridge.call<{ name: string }>("models.save", { ...asked(draft), ...(connected?.pictures !== undefined && { pictures: connected.pictures }), ...(connected?.thinks && { thinks: true }) });
        return saved;
      } catch (e) {
        if (mine === turn.current) setTrouble({ title: e instanceof BridgeError ? e.message : String(e), line: "", way: "again", mayBeRight: false });
        return null;
      }
    },
    fail: (words) => setTrouble({ title: words, line: "", way: "again", mayBeRight: false }),
  };
};
