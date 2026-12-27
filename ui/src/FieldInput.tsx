import { open } from "@tauri-apps/plugin-dialog";
import { useId, useState } from "react";
import { fileName, type Field, type Limit, type Value } from "./api";
import { t } from "./language";

type Props = { field: Field; limits: Limit[]; value: Value; onChange: (value: Value) => void };

export function FieldInput({ field, limits, value, onChange }: Props) {
  const id = useId();
  if (field.type === "toggle") {
    return (
      <div className="field">
        <label className="check">
          <input type="checkbox" checked={value === true} onChange={(e) => onChange(e.target.checked)} />
          {t(field.label)}
        </label>
        {field.help && <small>{t(field.help)}</small>}
      </div>
    );
  }
  return (
    <div className="field">
      <label htmlFor={id}>{t(field.label)}</label>
      <Control id={id} field={field} limits={limits} value={value} onChange={onChange} />
      {field.help && <small>{t(field.help)}</small>}
      {limits.map(({ choice, reason }) => (
        <small key={reason}>
          {t("Not on this PC: {option}.", { option: t((field.type === "choice" && field.options.find(([key]) => key === choice?.[1])?.[1]) || "") })} {t(reason)}
        </small>
      ))}
    </div>
  );
}

function Control({ id, field, limits, value, onChange }: Props & { id: string }) {
  switch (field.type) {
    case "choice":
      return (
        <select id={id} value={String(value)} onChange={(e) => onChange(e.target.value)}>
          {field.options.map(([key, label]) => (
            <option key={key} value={key} disabled={limits.some((limit) => limit.choice?.[1] === key)}>
              {t(label)}
            </option>
          ))}
        </select>
      );
    case "number":
      return <NumberInput id={id} field={field} value={value} onChange={onChange} />;
    case "file":
      return <FileInput id={id} extensions={field.extensions} value={String(value)} onChange={onChange} />;
    case "password":
      return <PasswordInput id={id} value={String(value)} onChange={onChange} />;
    case "text":
    case "time":
      return <input id={id} value={String(value)} placeholder={t(field.placeholder)} dir="auto" spellCheck={false} onChange={(e) => onChange(e.target.value)} />;
    default:
      return null;
  }
}

function NumberInput({ id, field, value, onChange }: Omit<Props, "limits"> & { id: string; field: Extract<Field, { type: "number" }> }) {
  // Keeps what is being typed, so the box can be empty for a moment.
  const [draft, setDraft] = useState(String(value));
  return (
    <span className="number">
      <input
        id={id}
        type="number"
        min={field.min}
        max={field.max}
        step="any"
        required
        value={draft}
        onChange={(e) => {
          setDraft(e.target.value);
          if (!Number.isNaN(e.target.valueAsNumber)) onChange(e.target.valueAsNumber);
        }}
      />
      {t(field.unit)}
    </span>
  );
}

function FileInput({ id, extensions, value, onChange }: { id: string; extensions: string[]; value: string; onChange: (value: string) => void }) {
  const choose = async () => {
    const file = await open({ filters: [{ name: t("Files for this option"), extensions }] });
    if (file) onChange(file);
  };
  return (
    <span className="number">
      <button id={id} type="button" className="choose" title={value} onClick={() => void choose()}>
        {value ? fileName(value) : t("Choose a file")}
      </button>
      {value && (
        <button type="button" onClick={() => onChange("")}>
          {t("Clear")}
        </button>
      )}
    </span>
  );
}

function PasswordInput({ id, value, onChange }: { id: string; value: string; onChange: (value: string) => void }) {
  const [visible, setVisible] = useState(false);
  return (
    <span className="number">
      <input id={id} type={visible ? "text" : "password"} required autoComplete="off" value={value} onChange={(e) => onChange(e.target.value)} />
      <button type="button" onClick={() => setVisible(!visible)}>
        {visible ? t("Hide") : t("Show")}
      </button>
    </span>
  );
}
