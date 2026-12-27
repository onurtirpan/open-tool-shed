import { open } from "@tauri-apps/plugin-dialog";
import { ArrowDown, ArrowUp, Plus, X } from "lucide-react";
import { useState } from "react";
import { api, failure, fileName, type Field, type Limit, type Tool, type Value, type Values } from "./api";
import { FieldInput } from "./FieldInput";
import { ToolIcon } from "./icons";
import { t } from "./language";

type Props = {
  tool: Tool;
  limits: Limit[];
  /** A link that was pasted into the search. */
  link: string;
  files: string[];
  setFiles: (files: string[]) => void;
  addFiles: (files: string[]) => void;
  onStarted: () => void;
};

/** Options stay as they were when you come back to a tool. Passwords don't. */
const remembered = new Map<string, Values>();

/** The usual value, or the first one this PC can run. */
function defaultOf(field: Field, limits: Limit[]): Value {
  if (field.type !== "choice") return "default" in field ? field.default : "";
  const works = (key: string) => !limits.some((limit) => limit.choice?.[0] === field.key && limit.choice[1] === key);
  return works(field.default) ? field.default : (field.options.find(([key]) => works(key))?.[0] ?? field.default);
}

export function ToolPage({ tool, limits, link, files, setFiles, addFiles, onStarted }: Props) {
  const [values, setValues] = useState<Values>(
    () => remembered.get(tool.id) ?? Object.fromEntries(tool.fields.map((field) => [field.key, defaultOf(field, limits)])),
  );
  const [text, setText] = useState(link);
  const [problem, setProblem] = useState("");
  const { input } = tool;
  const takesFiles = input.kind === "eachFile" || input.kind === "allFiles";
  const ready = takesFiles ? files.length >= (input.kind === "allFiles" ? input.min : 1) : input.kind === "none" || text.trim() !== "";

  const change = (key: string, value: Value) => {
    const next = { ...values, [key]: value };
    setValues(next);
    remembered.set(tool.id, Object.fromEntries(tool.fields.map((f) => [f.key, f.type === "password" ? "" : next[f.key]!])));
  };

  const browse = async () => {
    const filters = takesFiles && input.extensions.length > 0 ? [{ name: t("Files for this tool"), extensions: input.extensions }] : [];
    const chosen = await open({ multiple: true, filters });
    if (chosen) addFiles(chosen);
  };

  const start = async () => {
    try {
      setProblem("");
      await api.addJob(tool.id, takesFiles ? files : [], text, values);
      if (takesFiles) setFiles([]);
      onStarted();
    } catch (error) {
      setProblem(failure(error).message);
    }
  };

  const move = (from: number, to: number) => {
    const next = [...files];
    next.splice(to, 0, ...next.splice(from, 1));
    setFiles(next);
  };

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        void start();
      }}
    >
      <header className="title">
        <ToolIcon tool={tool} size={34} />
        <div>
          <h1>{t(tool.name)}</h1>
          <p>{t(tool.about)}</p>
        </div>
      </header>

      {takesFiles && files.length > 0 && (
        <ol className={input.kind === "allFiles" ? "files numbered" : "files"}>
          {files.map((file, i) => (
            <li key={file}>
              <span title={file} dir="auto">{fileName(file)}</span>
              {input.kind === "allFiles" && (
                <>
                  <IconButton label={t("Move {file} up", { file: fileName(file) })} disabled={i === 0} onClick={() => move(i, i - 1)} icon={<ArrowUp size={16} />} />
                  <IconButton
                    label={t("Move {file} down", { file: fileName(file) })}
                    disabled={i === files.length - 1}
                    onClick={() => move(i, i + 1)}
                    icon={<ArrowDown size={16} />}
                  />
                </>
              )}
              <IconButton label={t("Take {file} off the list", { file: fileName(file) })} onClick={() => setFiles(files.filter((f) => f !== file))} icon={<X size={16} />} />
            </li>
          ))}
        </ol>
      )}
      {takesFiles && (
        <button type="button" className={files.length > 0 ? "add" : "add empty"} onClick={() => void browse()}>
          <Plus size={18} aria-hidden /> {files.length > 0 ? t("Add more files") : t("Choose files, or drop them here")}
        </button>
      )}
      {input.kind === "text" && (
        <label className="field wide">
          <span>{t(input.label)}</span>
          <textarea value={text} rows={tool.category === "download" ? 1 : 8} spellCheck={false} dir="auto" autoFocus onChange={(e) => setText(e.target.value)} />
        </label>
      )}

      <div className="fields">
        {tool.fields
          .filter((field) => !field.when || field.when[1].includes(String(values[field.when[0]])))
          .map((field) => (
            <FieldInput
              key={field.key}
              field={field}
              limits={limits.filter((limit) => limit.choice?.[0] === field.key)} value={values[field.key]!} onChange={(value) => change(field.key, value)} />
          ))}
      </div>

      {problem && (
        <p className="problem" role="alert">
          {t(problem)}
        </p>
      )}
      <button className="primary" disabled={!ready}>
        {t(tool.name)}
      </button>
    </form>
  );
}

function IconButton({ label, icon, ...rest }: { label: string; icon: React.ReactNode; disabled?: boolean; onClick: () => void }) {
  return (
    <button type="button" className="icon" aria-label={label} title={label} {...rest}>
      {icon}
    </button>
  );
}
