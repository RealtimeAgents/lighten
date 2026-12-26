// Appearance: when the avatar shows, her size, the character (one the app comes with, or a folder
// of the user's own) and the bubbles of her menu; the panel under her and the blue
// cursor (`settings.set`, `appearance.get`, `appearance.chooseModel`).
import React, { useEffect, useState } from "react";
import { bridge } from "../../host";
import { language, t } from "../../i18n";
import { system } from "../../system";
import { Button, Switch } from "../../ui";
import { useSetting, useSwitch } from "../app";
import { isDefault, type AppearanceView, type AvatarShown, type AvatarSize, type Bubble, type TextSize } from "../state";
import { Picker } from "../Picker";
import { Choice, fieldClass, PageHead, selectClass, SettingRow, SettingsGroup, words } from "../ui";
import { useEscape } from "../escape";

const SIZES: AvatarSize[] = ["small", "medium", "large"];
const SHOWN: AvatarShown[] = ["always", "while_running", "never"];
/** The choices of a row by their words. */
const choicesOf = <T extends AvatarSize | AvatarShown | TextSize>(values: T[]) => values.map((value) => ({ value, label: t(`appearance.${value}` as const) }));

const ITEMS: Exclude<Bubble, object>[] = ["talk", "live", "persistent", "menu", "type", "stop", "settings", "history", "card"];
const MOST_BUBBLES = 4;
/** The last of what can be added: a task of the user's own, which no item is called. */
const OWN = "own task";
/** All of what has just come is in sight, its buttons too. */
const intoSight = (el: HTMLElement | null) => el?.scrollIntoView({ block: "nearest" });
/** The bolt of the app's icon, as `avatar_model` names it. */
const BOLT = "bolt";
const labelOf = (bubble: Bubble) => (typeof bubble === "string" ? t(`bubbles.${bubble}`) : bubble.label);
const small = "cursor-pointer rounded-md px-[6px] text-ink-3 hover:bg-wash hover:text-text disabled:cursor-not-allowed disabled:opacity-40";

/** The bubbles of her menu, in words; changed, each is moved or taken out, and one of the app's or a task of the user's put in. */
const Bubbles: React.FC<{ disabled: boolean }> = ({ disabled }) => {
  const s = useSetting("bubbles");
  const list = s.value;
  const [opened, setOpened] = useState(false);
  useEscape(opened, () => setOpened(false));
  const open = opened && !disabled;
  /** A task of the user's own, while it is written. */
  const [own, setOwn] = useState<{ label: string; task: string } | null>(null);
  useEscape(own !== null, () => setOwn(null));
  const left = ITEMS.filter((name) => !list.includes(name));
  const placeOf = (bubble: Bubble, now: Bubble[]) => now.findIndex((one) => isDefault(one, bubble));
  const move = (bubble: Bubble, by: number) =>
    void s.edit((now) => {
      const next = [...now];
      const from = placeOf(bubble, now);
      if (from >= 0) next.splice(Math.max(0, from + by), 0, ...next.splice(from, 1));
      return next;
    });
  const editor = (
    <div className="flex flex-col gap-[6px]">
      <ol className="m-0 flex list-none flex-col gap-[2px] p-0">
        {list.map((bubble, i) => {
          const name = labelOf(bubble);
          return (
            <li key={i} className="flex items-center gap-2 rounded-md px-[6px] py-[2px] text-small hover:bg-wash">
              <span data-testid="bubble-item" className="min-w-0 flex-1 truncate">
                {typeof bubble === "string" ? name : t("meta.named", { name, value: bubble.task })}
              </span>
              <button type="button" aria-label={t("lists.move_up", { name })} disabled={i === 0} onClick={() => move(bubble, -1)} className={small}>
                ↑
              </button>
              <button type="button" aria-label={t("lists.move_down", { name })} disabled={i === list.length - 1} onClick={() => move(bubble, 1)} className={small}>
                ↓
              </button>
              <button type="button" aria-label={t("common.remove_it", { name })} onClick={() => void s.edit((now) => now.filter((_, j) => j !== placeOf(bubble, now)))} className={small}>
                ×
              </button>
            </li>
          );
        })}
      </ol>
      {list.length >= MOST_BUBBLES ? (
        <p className="m-0 text-small text-ink-2">{t("appearance.bubbles_full")}</p>
      ) : (
        !own && (
          <select
            aria-label={t("appearance.add_bubble")}
            value=""
            onChange={(e) => {
              const added = e.target.value;
              if (added === OWN) setOwn({ label: "", task: "" });
              else void s.edit((now) => [...now, added as Bubble]);
            }}
            className={`${selectClass} self-start`}
          >
            <option value="">{t("common.add_more")}</option>
            {left.map((name) => (
              <option key={name} value={name}>
                {t(`bubbles.${name}`)}
              </option>
            ))}
            <option value={OWN}>{t("appearance.own")}</option>
          </select>
        )
      )}
      {own && list.length < MOST_BUBBLES && (
        <form
          ref={intoSight}
          className="flex flex-col gap-[10px] rounded-md border border-line p-3"
          onSubmit={(e) => {
            e.preventDefault();
            const added = { label: own.label.trim(), task: own.task.trim() };
            void s.edit((now) => [...now, added]).then((is) => is && setOwn(null));
          }}
        >
          {([["label", "own_name"], ["task", "own_does"]] as const).map(([part, called]) => (
            <label key={part} className="flex flex-col gap-1 text-small">
              {t(`appearance.${called}`)}
              <input
                autoFocus={part === "label"}
                value={own[part]}
                onChange={(e) => setOwn({ ...own, [part]: e.target.value })}
                placeholder={t(`appearance.${called}_example`)}
                className={`${fieldClass} w-full`}
              />
            </label>
          ))}
          <div className="flex justify-end gap-2">
            <Button type="button" variant="outline" onClick={() => setOwn(null)}>
              {t("common.cancel")}
            </Button>
            <Button type="submit" disabled={!own.label.trim() || !own.task.trim()}>
              {t("common.add")}
            </Button>
          </div>
        </form>
      )}
    </div>
  );
  return (
    <SettingRow
      id="bubbles"
      title={t("appearance.bubbles")}
      line={list.map(labelOf).join(t("meta.comma")) || t("common.none")}
      onReset={s.reset}
      isDefault={isDefault(list, s.fallback)}
      problem={s.problem}
      off={disabled}
      below={open && editor}
    >
      <Button variant="outline" disabled={disabled} aria-expanded={open} onClick={() => setOpened(!open)}>
        {t(open ? "common.done" : "common.change_more")}
      </Button>
    </SettingRow>
  );
};

const Avatar: React.FC = () => {
  const shownWhen = useSetting("avatar_shown");
  const size = useSetting("avatar_size");
  const model = useSetting("avatar_model");
  const [build, setBuild] = useState<AppearanceView | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  const look = () => bridge.call<AppearanceView>("appearance.get").then(setBuild, (e) => setProblem(words(e)));
  useEffect(() => void look(), [model.value]);
  const allow = async (hash: string) => {
    try {
      await bridge.call("appearance.allow", { hash });
      setProblem(null);
    } catch (e) {
      setProblem(words(e));
    }
    await look();
  };
  const asks = build?.figure && !build.figure.allowed ? build.figure : null;

  const never = shownWhen.value === "never";
  const choose = async () => {
    try {
      const { folder } = await bridge.call<{ folder: string | null }>("appearance.chooseModel");
      setProblem(null);
      if (folder) await model.set(folder);
    } catch (e) {
      setProblem(words(e));
    }
  };
  // What the app comes with is null: the figure this build has, else the bolt of the app's icon,
  // which has its name only where it is not that.
  const own = model.value !== null && model.value !== BOLT ? model.value : null;
  const figures = [
    ...(build?.bundled ? [{ value: "", title: typeof build.bundled === "string" ? build.bundled : (build.bundled[language()] ?? build.bundled.en) }] : []),
    { value: build?.bundled ? BOLT : "", title: t("appearance.bolt") },
    ...(own ? [{ value: own, title: own.split("/").filter(Boolean).pop() ?? own, line: own }] : []),
  ];
  const figure = figures.find((one) => one.value === (model.value ?? "")) ?? figures[0];

  return (
    <SettingsGroup title={t("appearance.avatar")}>
      <SettingRow
        id="avatar_shown"
        title={t("appearance.shown")}
        onReset={shownWhen.reset}
        isDefault={isDefault(shownWhen.value, shownWhen.fallback)}
        problem={shownWhen.problem}
      >
        <Choice id="avatar_shown" choices={choicesOf(SHOWN)} value={shownWhen.value} onChoose={(value) => shownWhen.set(value)} />
      </SettingRow>
      <SettingRow id="avatar_size" title={t("appearance.size")} off={never} onReset={never ? undefined : size.reset} isDefault={isDefault(size.value, size.fallback)} problem={size.problem}>
        <Choice id="avatar_size" choices={choicesOf(SIZES)} value={size.value} disabled={never} onChoose={(value) => size.set(value)} />
      </SettingRow>
      {system.has.figures && (
        <SettingRow
          id="avatar_model"
          title={t("appearance.model")}
          line={build && t(build.live2d ? "appearance.model_line" : "appearance.model_line_plain")}
          off={never}
          onReset={never ? undefined : model.reset}
          isDefault={isDefault(model.value, model.fallback)}
          problem={problem ?? model.problem}
        >
          {build && (
            <Picker
              id="avatar-model-pick"
              label={t("appearance.model")}
              shown={figure.title}
              value={figure.value}
              items={figures}
              onPick={(value) => void model.set(value || null)}
              links={[{ title: t("appearance.choose_folder"), onClick: () => void choose() }]}
              disabled={never}
            />
          )}
        </SettingRow>
      )}
      {asks && (
        <SettingRow
          id="avatar_figure"
          title={asks.changed ? t("python.changed", { file: "figure.js" }) : "figure.js"}
          line={t("appearance.figure_about")}
        >
          <Button variant="outline" onClick={() => void allow(asks.hash)}>
            {t("python.allow")}
          </Button>
        </SettingRow>
      )}
      <Bubbles disabled={never} />
    </SettingsGroup>
  );
};

const TEXTS: TextSize[] = ["small", "medium", "large", "largest"];

export const Appearance: React.FC = () => {
  const text = useSetting("text_size");
  const idle = useSwitch("card_idle");
  const expanded = useSwitch("card_expanded");
  const cursor = useSwitch("cursor");
  return (
    <>
      <PageHead title={t("pages.appearance")} />
      <SettingsGroup>
        <SettingRow id="text_size" title={t("appearance.text")} onReset={text.reset} isDefault={isDefault(text.value, text.fallback)} problem={text.problem}>
          <Choice id="text_size" choices={choicesOf(TEXTS)} value={text.value} onChoose={(value) => text.set(value)} />
        </SettingRow>
      </SettingsGroup>
      {system.has.avatar && <Avatar />}
      <SettingsGroup title={t("appearance.panel")}>
        <SettingRow {...idle.row} title={t("appearance.idle")}>
          <Switch {...idle.toggle} />
        </SettingRow>
        <SettingRow {...expanded.row} title={t("appearance.steps")} line={t("appearance.steps_line")}>
          <Switch {...expanded.toggle} />
        </SettingRow>
        <SettingRow {...cursor.row} title={t("appearance.cursor")} line={t("appearance.cursor_line")}>
          <Switch {...cursor.toggle} />
        </SettingRow>
      </SettingsGroup>
    </>
  );
};
