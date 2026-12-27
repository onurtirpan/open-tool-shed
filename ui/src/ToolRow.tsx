import { reasonAgainst, type Limit, type Tool } from "./api";
import { ToolIcon } from "./icons";
import { t } from "./language";

type RowProps = { tool: Tool; limits: Limit[]; active?: boolean; onPick: (id: string) => void };

/** A tool with what it does, or why this PC can't run it. */
export function ToolRow({ tool, limits, active, onPick }: RowProps) {
  const reason = reasonAgainst(tool, limits);
  return (
    <button
      ref={(row) => void (active && row?.scrollIntoView({ block: "nearest" }))}
      className={active ? "line active" : "line"}
      disabled={!!reason}
      onClick={() => onPick(tool.id)}
    >
      <ToolIcon tool={tool} size={22} />
      <span>
        <strong>{t(tool.name)}</strong>
        <small>{t(reason ?? tool.about)}</small>
      </span>
    </button>
  );
}

export function ToolRows({ tools, ...rest }: { tools: Tool[]; limits: Limit[]; onPick: (id: string) => void }) {
  return (
    <div className="lines two">
      {tools.map((tool) => (
        <ToolRow key={tool.id} tool={tool} {...rest} />
      ))}
    </div>
  );
}

type ResultsProps = { found: Tool[]; likely: Tool[]; active?: string; limits: Limit[]; onPick: (id: string) => void };

/** Answers of the search: tools named like it, then those that were probably meant. */
export function Results({ found, likely, active, limits, onPick }: ResultsProps) {
  const list = (title: string, tools: Tool[]) =>
    tools.length > 0 && (
      <section>
        <h2>{title}</h2>
        <div className="lines">
          {tools.map((tool) => (
            <ToolRow key={tool.id} tool={tool} active={tool.id === active} limits={limits} onPick={onPick} />
          ))}
        </div>
      </section>
    );
  return (
    <div className="home">
      {list(t("Found"), found)}
      {list(found.length > 0 ? t("Also likely") : t("Likely what you need"), likely)}
      {found.length + likely.length === 0 && <p>{t("No tool fits that. Say what you want to do, like “smaller video”, “join pdf” or “youtube”.")}</p>}
    </div>
  );
}
