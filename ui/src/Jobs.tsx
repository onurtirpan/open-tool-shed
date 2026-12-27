import { useState } from "react";
import { api, failure, fileName, isFinished, type Failure, type Job, type Outcome, type Tool } from "./api";

type Props = { title: string; jobs: Job[]; tools: Tool[]; onClear?: () => void };

export function Jobs({ title, jobs, tools, onClear }: Props) {
  if (jobs.length === 0 && !onClear) return null;
  return (
    <section className="jobs" aria-live="polite">
      <div className="row">
        <h2>{title}</h2>
        {onClear && jobs.some(isFinished) && <button onClick={onClear}>Clear finished</button>}
      </div>
      {jobs.length === 0 && <p>Nothing here yet. Start a tool and its progress shows up here.</p>}
      {[...jobs].reverse().map((job) => (
        <JobCard key={job.id} job={job} tool={tools.find((tool) => tool.id === job.tool)?.name ?? job.tool} />
      ))}
    </section>
  );
}

function JobCard({ job, tool }: { job: Job; tool: string }) {
  const { state } = job;
  const first = job.inputs[0];
  const subject = first ? fileName(first) + (job.inputs.length > 1 ? ` and ${job.inputs.length - 1} more` : "") : tool;
  return (
    <article className={`job ${state.name}`}>
      <div className="row">
        <strong title={first}>{subject}</strong>
        {first && <span className="soft">{tool}</span>}
        {!isFinished(job) && <button onClick={() => void api.cancelJob(job.id)}>Cancel</button>}
      </div>
      {state.name === "waiting" && <p className="soft">Waiting</p>}
      {state.name === "cancelled" && <p className="soft">Cancelled. Nothing was saved.</p>}
      {state.name === "running" && (
        // Some work can't say how far it is. Then the bar only shows that something is happening.
        <progress value={state.progress > 0 ? state.progress : undefined} aria-label={`${tool} progress`} />
      )}
      {state.name === "failed" && <Failed error={state.error} tool={tool} />}
      {state.name === "done" && <Done outcome={state.outcome} />}
    </article>
  );
}

function Failed({ error, tool }: { error: Failure; tool: string }) {
  return (
    <>
      <p className="problem">{error.message}</p>
      {error.detail && (
        <details>
          <summary>Technical details</summary>
          <pre>{error.detail}</pre>
          <Copy text={`${tool}: ${error.message}\n\n${error.detail}`} />
        </details>
      )}
    </>
  );
}

function Done({ outcome }: { outcome: Outcome }) {
  const [problem, setProblem] = useState("");
  const attempt = (action: Promise<void>) => action.then(() => setProblem(""), (error) => setProblem(failure(error).message));
  return (
    <>
      {outcome.warning && <p className="problem">{outcome.warning}</p>}
      {outcome.note && <p>{outcome.note}</p>}
      {/* As an image, so nothing inside the SVG can run. */}
      {outcome.preview && <img className="preview" alt="Preview" src={`data:image/svg+xml;utf8,${encodeURIComponent(outcome.preview)}`} />}
      {outcome.files.map((file) => (
        <div className="row result" key={file}>
          <span title={file}>{fileName(file)}</span>
          <button onClick={() => void attempt(api.openResult(file))}>Open</button>
          <button onClick={() => void attempt(api.showResult(file))}>Show in folder</button>
        </div>
      ))}
      {outcome.text !== null && (
        <>
          <textarea readOnly value={outcome.text} rows={Math.min(14, outcome.text.split("\n").length + 1)} aria-label="Result" />
          <Copy text={outcome.text} />
        </>
      )}
      {problem && <p className="problem">{problem}</p>}
    </>
  );
}

function Copy({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    await navigator.clipboard.writeText(text);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };
  return <button onClick={() => void copy()}>{copied ? "Copied" : "Copy"}</button>;
}
