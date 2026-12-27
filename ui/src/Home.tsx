import { open } from "@tauri-apps/plugin-dialog";
import { FolderOpen, Grid2x2, ListTodo, Plus } from "lucide-react";
import { useState } from "react";
import { fileName, reasonAgainst, type Category, type Limit, type Tool } from "./api";
import { CATEGORIES } from "./App";
import { byGoal, quickPicks, type Look } from "./goals";
import { ToolIcon } from "./icons";
import { mark, t } from "./language";
import { ToolRow, ToolRows } from "./ToolRow";

type Props = {
  look: Look;
  setLook: (look: Look) => void;
  /** Already only those that fit the files and the category. */
  tools: Tool[];
  limits: Limit[];
  files: string[];
  category?: Category;
  onPick: (id: string) => void;
  onFiles: (files: string[]) => void;
  onClearFiles: () => void;
};

const LOOKS: [Look, string, typeof Plus][] = [
  ["start", mark("Start"), FolderOpen],
  ["goals", mark("Goals"), ListTodo],
  ["wall", mark("Wall"), Grid2x2],
];

/** The home screen in three looks: begin with a file, with a goal, or with the tool. */
export function Home(props: Props) {
  const { look, setLook, tools, files, category, onClearFiles } = props;
  const what = files.length === 1 ? fileName(files[0]!) : t("{n} files", { n: files.length });
  const name = CATEGORIES.find(([id]) => id === category)?.[1];
  const title = look === "goals" ? t("I want to") : files.length > 0 ? t("What should happen with it?") : name ? t(name) : look === "start" ? t("What do you want to work on?") : t("All tools");
  const View = { start: Start, goals: Goals, wall: Wall }[look];
  return (
    <div className="home">
      <header className="row">
        <h1>{title}</h1>
        <div className="looks" role="group" aria-label={t("Look of this screen")}>
          {LOOKS.map(([id, label, Icon]) => (
            <button key={id} aria-pressed={look === id} onClick={() => setLook(id)}>
              <Icon size={16} aria-hidden /> {t(label)}
            </button>
          ))}
        </div>
      </header>
      {files.length > 0 && (
        <div className="note row">
          <bdi>{what}</bdi>
          <button onClick={onClearFiles}>{t("Cancel")}</button>
        </div>
      )}
      {files.length > 0 && tools.length === 0 ? <p>{t("No tool can take these files together. Try them one kind at a time.")}</p> : <View {...props} />}
    </div>
  );
}

const capital = (text: string) => text.charAt(0).toLocaleUpperCase(document.documentElement.lang) + text.slice(1);

function Start({ tools, limits, files, category, onPick, onFiles }: Props) {
  if (files.length > 0 || category) {
    return byGoal(tools).map((goal) => (
      <section key={goal.name}>
        <h2>{capital(t(goal.name))}</h2>
        <ToolRows tools={goal.tools} limits={limits} onPick={onPick} />
      </section>
    ));
  }
  const browse = async () => {
    const chosen = await open({ multiple: true });
    if (chosen) onFiles(chosen);
  };
  return (
    <>
      <button className="add empty" onClick={() => void browse()}>
        <Plus size={20} aria-hidden />
        <span>
          {t("Choose files, or drop them here")}
          <small>{t("You then see only the tools that fit. Have a link? Paste it into the search.")}</small>
        </span>
      </button>
      <section>
        <h2>{t("Quick picks")}</h2>
        <ToolRows tools={quickPicks(tools)} limits={limits} onPick={onPick} />
      </section>
      <section>
        <h2>{t("All tools")}</h2>
        <div className="index">
          {CATEGORIES.map(([id, name]) => (
            <div key={id}>
              <h3>{t(name)}</h3>
              {tools
                .filter((tool) => tool.category === id)
                .map((tool) => {
                  const reason = reasonAgainst(tool, limits);
                  return (
                    <button key={tool.id} title={t(reason ?? tool.about)} disabled={!!reason} onClick={() => onPick(tool.id)}>
                      {t(tool.name)}
                    </button>
                  );
                })}
            </div>
          ))}
        </div>
      </section>
    </>
  );
}

function Goals({ tools, limits, onPick }: Props) {
  const [chosen, setChosen] = useState("");
  const goals = byGoal(tools);
  const goal = goals.find((g) => g.name === chosen) ?? goals[0];
  if (!goal) return null;
  return (
    <div className="goals">
      <div className="goal-list">
        {goals.map((g) => (
          <button key={g.name} aria-current={g === goal ? "true" : undefined} onClick={() => setChosen(g.name)}>
            {t(g.name)}
          </button>
        ))}
      </div>
      <div className="lines">
        {goal.tools.map((tool) => (
          <ToolRow key={tool.id} tool={tool} limits={limits} onPick={onPick} />
        ))}
      </div>
    </div>
  );
}

/** Every tool hangs on a pegboard as a tag. */
function Wall({ tools, limits, category, onPick }: Props) {
  return CATEGORIES.map(([id, name]) => {
    const group = tools.filter((tool) => tool.category === id);
    return (
      group.length > 0 && (
        <section key={id}>
          {!category && <h2 className="sign">{t(name)}</h2>}
          <div className="tags">
            {group.map((tool) => {
              const reason = reasonAgainst(tool, limits);
              return (
                <button key={tool.id} className="tag" title={t(reason ?? tool.about)} disabled={!!reason} onClick={() => onPick(tool.id)}>
                  <ToolIcon tool={tool} size={26} />
                  <span>{t(tool.name)}</span>
                  {reason && <small>{t(reason)}</small>}
                </button>
              );
            })}
          </div>
        </section>
      )
    );
  });
}
