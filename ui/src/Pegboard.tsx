import { fileName, type Tool } from "./api";
import { CATEGORIES } from "./App";
import { ToolIcon } from "./icons";

type Props = { tools: Tool[]; files: string[]; searching: boolean; onPick: (id: string) => void; onClearFiles: () => void };

/** The home screen: every tool hangs on the wall as a tag. */
export function Pegboard({ tools, files, searching, onPick, onClearFiles }: Props) {
  return (
    <>
      {files.length > 0 && (
        <div className="note row">
          <span>
            {files.length === 1 ? fileName(files[0]!) : `${files.length} files`}: pick what to do.
          </span>
          <button onClick={onClearFiles}>Cancel</button>
        </div>
      )}
      {tools.length === 0 && (
        <p className="note">
          {searching ? "No tool with that name. Try a word like “compress” or “pdf”." : files.length > 0 ? "No tool can take these files together." : ""}
        </p>
      )}
      {CATEGORIES.map(([id, name]) => {
        const group = tools.filter((tool) => tool.category === id);
        return (
          group.length > 0 && (
            <section key={id}>
              <h2 className="sign">{name}</h2>
              <div className="tags">
                {group.map((tool) => (
                  <button key={tool.id} className="tag" title={tool.about} onClick={() => onPick(tool.id)}>
                    <ToolIcon tool={tool} size={26} />
                    <span>{tool.name}</span>
                  </button>
                ))}
              </div>
            </section>
          )
        );
      })}
    </>
  );
}
