import { useCallback, useEffect, useState } from "react";
import { api, failure, type Assistant, type Integrations } from "./api";
import { t } from "./language";

/** One row per assistant. Every tick takes effect right away, and taking it off undoes it. */
export function Assistants() {
  const [state, setState] = useState<Integrations | null>(null);
  const [busy, setBusy] = useState("");
  const [problem, setProblem] = useState("");
  const [copied, setCopied] = useState(false);

  const load = useCallback(async () => {
    setState(await api.integrations());
  }, []);
  useEffect(() => {
    load().catch((error) => setProblem(failure(error).message));
  }, [load]);

  const change = async (what: string, action: () => Promise<unknown>) => {
    setBusy(what);
    setProblem("");
    try {
      await action();
    } catch (error) {
      setProblem(failure(error).message);
    }
    await load().catch(() => {});
    setBusy("");
  };

  const copyInstructions = async () => {
    try {
      await navigator.clipboard.writeText(await api.assistantInstructions());
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch (error) {
      setProblem(failure(error).message);
    }
  };

  const box = (assistant: Assistant, part: "skill" | "mcp", label: string) => (
    <label className="check">
      <input
        type="checkbox"
        checked={assistant[part]}
        disabled={busy !== "" || (!assistant.found && !assistant[part])}
        onChange={(event) => {
          const wanted = { skill: assistant.skill, mcp: assistant.mcp, [part]: event.target.checked };
          void change(assistant.name, () => api.setAssistant(assistant.id, wanted.skill, wanted.mcp));
        }}
      />
      {label}
    </label>
  );

  if (!state) return <p className="soft">{problem ? t(problem) : t("Looking for assistants")}</p>;
  return (
    <div className="assistants">
      {state.assistants.map((assistant) => (
        <div className="row" key={assistant.id}>
          <strong>{assistant.name}</strong>
          {assistant.found || assistant.skill || assistant.mcp ? (
            <>
              {box(assistant, "skill", t("Skill"))}
              {box(assistant, "mcp", t("MCP server"))}
              {busy === assistant.name && <span className="soft">{t("Setting up")}</span>}
            </>
          ) : (
            <span className="soft">{t("not found on this PC")}</span>
          )}
        </div>
      ))}
      <div className="row">
        <strong>{t("Any other")}</strong>
        <span className="grow">{t("Paste the instructions into it, and it adds the tools to itself.")}</span>
        <button type="button" onClick={() => void copyInstructions()}>
          {copied ? t("Copied") : t("Copy instructions")}
        </button>
      </div>
      <div className="row">
        <strong>{t("Terminal")}</strong>
        <label className="check">
          <input
            type="checkbox"
            checked={state.terminal}
            disabled={busy !== ""}
            onChange={(event) => void change("terminal", () => api.setTerminal(event.target.checked))}
          />
          {t("The command “ots” works everywhere")}
        </label>
      </div>
      <div className="row">
        <strong>{t("Right-click")}</strong>
        <label className="check">
          <input
            type="checkbox"
            checked={state.menu}
            disabled={busy !== ""}
            onChange={(event) => void change("menu", () => api.setMenu(event.target.checked))}
          />
          {t("Open Tool Shed in the menu of every file")}
        </label>
      </div>
      {problem && <p className="problem">{t(problem)}</p>}
      <p className="soft">
        {t("A skill teaches the assistant the “ots” command and is enough for most people. An MCP server gives it the tools directly. Start the assistant again afterwards.")}
      </p>
    </div>
  );
}

/** Shown once, at the first start. */
export function Welcome({ onClose }: { onClose: () => void }) {
  const close = () => {
    void api.assistantsAsked();
    onClose();
  };
  return (
    <dialog className="welcome" ref={(d) => void (d && !d.open && d.showModal())} onClose={close}>
      <h2>{t("Use the tools from your AI assistant too?")}</h2>
      <p>{t("Then you can say “make this video small enough for email” and it uses Open Tool Shed on your PC. Nothing is changed unless you tick it.")}</p>
      <Assistants />
      <div className="row">
        <button className="primary" autoFocus onClick={(event) => event.currentTarget.closest("dialog")?.close()}>
          {t("Done")}
        </button>
        <span className="soft">{t("You can change this in Settings.")}</span>
      </div>
    </dialog>
  );
}
