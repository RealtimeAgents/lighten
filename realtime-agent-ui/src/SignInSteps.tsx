// What the user does to sign in to ChatGPT, once there is a code: copy it, and paste it into the page. On
// the setup's card and in Settings' row. The code stays, and the page can be opened again, until the
// sign-in is over, however often the page was closed in between.
import React from "react";
import { bridge } from "./host";
import { t } from "./i18n";
import { cancelSignIn, type SignIn } from "./signIn";
import { Button, CopyButton } from "./ui";
import { WebAddress } from "./WebAddress";

const Step: React.FC<{ number: number; title: string; onBlue?: boolean; children: React.ReactNode }> = ({ number, title, onBlue, children }) => (
  <li className="flex flex-col gap-[7px]">
    <span className="flex items-center gap-[8px] text-small font-semibold leading-[1.4]">
      <span aria-hidden="true" className={`grid size-[19px] shrink-0 place-items-center rounded-full text-label ${onBlue ? "bg-white/25" : "bg-wash"}`}>
        {number}
      </span>
      {title}
    </span>
    <span className="flex flex-wrap items-center gap-x-[12px] gap-y-[6px] ps-[27px]">{children}</span>
  </li>
);

export const SignInSteps: React.FC<{ at: Extract<SignIn, { state: "code" }>; onBlue?: boolean }> = ({ at: { code, page }, onBlue }) => {
  const open = () => void bridge.call("chatgpt.openPage");
  const button = onBlue ? "white" : "outline";
  return (
    <div className="flex w-full flex-col gap-[11px] text-start">
      <ol className="m-0 flex list-none flex-col gap-[11px] p-0">
        <Step number={1} title={t("sign_in.copy_code")} onBlue={onBlue}>
          <code data-testid="chatgpt-code" className={`cursor-text select-all whitespace-nowrap rounded-[7px] px-[11px] py-[3px] font-mono text-[17px] font-bold leading-[1.35] tracking-wider ${onBlue ? "bg-white text-[#10131c]" : "bg-wash"}`}>
            {code}
          </code>
          <CopyButton text={code} label={t("common.copy")} as={Button} variant={button} className="whitespace-nowrap" />
        </Step>
        <Step number={2} title={t("sign_in.paste_code")} onBlue={onBlue}>
          <Button variant={button} onClick={open} className="whitespace-nowrap">
            {t("sign_in.open")}
          </Button>
          <button type="button" onClick={() => void cancelSignIn()} className="cursor-pointer whitespace-nowrap text-small underline underline-offset-[3px]">
            {t("common.cancel")}
          </button>
        </Step>
      </ol>
      <p className={`m-0 text-small leading-[1.5] ${onBlue ? "text-white/90" : "text-ink-2"}`}>
        {t("sign_in.not_opened")}
        <br />
        <WebAddress page={page} onOpen={open} onBlue={onBlue} />
      </p>
    </div>
  );
};
