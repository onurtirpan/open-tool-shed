import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { ListChecks, Search, Settings as Gear } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { accepts, api, failure, fileName, isFinished, type Category, type Job, type Limit, type Tool } from "./api";
import { Jobs } from "./Jobs";
import { Pegboard } from "./Pegboard";
import { Settings } from "./Settings";
import { ToolPage } from "./ToolPage";
import { Welcome } from "./Assistants";

export const CATEGORIES: [Category, string][] = [
  ["video", "Video"],
  ["audio", "Audio"],
  ["images", "Images"],
  ["pdf", "PDF"],
  ["download", "Download"],
  ["developer", "Developer"],
];

type Page = { name: "board"; category?: Category } | { name: "tool"; id: string } | { name: "jobs" } | { name: "settings" };

export function App() {
  const [tools, setTools] = useState<Tool[]>([]);
  const [limits, setLimits] = useState<Limit[]>([]);
  const [jobs, setJobs] = useState<Job[]>([]);
  const [page, setPage] = useState<Page>({ name: "board" });
  const [search, setSearch] = useState("");
  const [files, setFiles] = useState<string[]>([]);
  const [dragging, setDragging] = useState(false);
  const [closing, setClosing] = useState(false);
  const [welcome, setWelcome] = useState(false);
  const [problem, setProblem] = useState("");
  const searchBox = useRef<HTMLInputElement>(null);

  const reloadJobs = useCallback(async () => {
    const list = await api.jobs();
    // This answer can be older than an event that arrived meanwhile. Finished stays finished.
    setJobs((old) => list.map((job) => old.find((known) => known.id === job.id && isFinished(known)) ?? job));
  }, []);
  const tool = page.name === "tool" ? tools.find((t) => t.id === page.id) : undefined;

  useEffect(() => {
    // First what this PC can't run, so that no tool changes its look after it appeared.
    api
      .limits(false)
      .then(setLimits, () => {})
      .then(() => api.tools().then(setTools, (e) => setProblem(failure(e).message)))
      .then(() => api.limits(true).then(setLimits, () => {}));
    void reloadJobs();
    api.settings().then((settings) => setWelcome(!settings.assistantsAsked), () => {});
    const stops = [
      listen<Job>("job", ({ payload }) => {
        setJobs((old) => {
          const known = old.find((job) => job.id === payload.id);
          // Two steps of a job can arrive in the wrong order. Finished stays finished.
          if (known && isFinished(known)) return old;
          return known ? old.map((job) => (job === known ? payload : job)) : [...old, payload];
        });
      }),
      listen("confirm-close", () => setClosing(true)),
    ];
    return () => stops.forEach((stop) => void stop.then((f) => f()));
  }, [reloadJobs]);

  const addFiles = useCallback(
    (paths: string[]) => {
      if (tool) {
        const good = paths.filter((path) => accepts(tool, [path]));
        const bad = paths.filter((path) => !good.includes(path));
        setProblem(bad.length > 0 ? `${bad.map(fileName).join(", ")} can't be used with ${tool.name}.` : "");
        setFiles((old) => [...old, ...good.filter((path) => !old.includes(path))]);
      } else {
        setProblem("");
        setFiles(paths);
        setSearch("");
        setPage({ name: "board" });
      }
    },
    [tool],
  );

  // Listens once and always calls the newest version. Listening again on every page change would
  // miss files dropped in between.
  const latestAddFiles = useRef(addFiles);
  useLayoutEffect(() => {
    latestAddFiles.current = addFiles;
  });
  useEffect(() => {
    const stop = getCurrentWebview().onDragDropEvent(({ payload }) => {
      setDragging(payload.type === "enter" || payload.type === "over");
      if (payload.type === "drop") latestAddFiles.current(payload.paths);
    });
    return () => void stop.then((f) => f());
  }, []);

  // Files from the right-click menu. Windows sends a selection one by one, so they are collected.
  useEffect(() => {
    let last = 0;
    const collect = async () => {
      const opened = await api.openedFiles();
      if (opened.length === 0) return;
      const continues = Date.now() - last < 3000;
      last = Date.now();
      setPage({ name: "board" });
      setSearch("");
      setFiles((old) => [...new Set([...(continues ? old : []), ...opened])]);
    };
    void collect();
    const stop = listen("opened", () => void collect());
    return () => void stop.then((f) => f());
  }, []);

  const go = useCallback((next: Page) => {
    setPage(next);
    setProblem("");
    if (next.name !== "tool") setFiles([]);
  }, []);

  const pick = useCallback(
    (id: string) => {
      // Files dropped on the board come along to the tool.
      setPage({ name: "tool", id });
      setSearch("");
      setProblem("");
    },
    [],
  );

  const shown = useMemo(() => {
    const words = search.toLowerCase().split(/\s+/).filter(Boolean);
    const category = page.name === "board" ? page.category : undefined;
    return tools.filter((t) => {
      const text = `${t.name} ${t.about} ${t.category}`.toLowerCase();
      if (words.length > 0) return words.every((word) => text.includes(word));
      return (!category || t.category === category) && (files.length === 0 || accepts(t, files));
    });
  }, [tools, search, page, files]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.ctrlKey && event.key.toLowerCase() === "k") {
        event.preventDefault();
        searchBox.current?.select();
      } else if (event.key === "Escape" && !closing && !welcome) {
        setSearch("");
        go({ name: "board" });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [go, closing, welcome]);

  const first = shown.find((t) => !limits.some((limit) => limit.tool === t.id && !limit.choice));
  const running = jobs.filter((job) => !isFinished(job)).length;
  const onBoard = page.name === "board" || search !== "";

  return (
    <div className="app">
      <nav className="side">
        <button className="brand" onClick={() => go({ name: "board" })}>
          Open Tool Shed
        </button>
        <label className="search">
          <Search size={16} aria-hidden />
          <input
            ref={searchBox}
            value={search}
            placeholder="Find a tool"
            aria-label="Find a tool"
            title="Ctrl+K"
            onChange={(e) => setSearch(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && first && search && pick(first.id)}
          />
        </label>
        <NavItem active={page.name === "board" && !page.category} onClick={() => go({ name: "board" })}>
          All tools
        </NavItem>
        {CATEGORIES.map(([id, name]) => (
          <NavItem
            key={id}
            active={(page.name === "board" && page.category === id) || tool?.category === id}
            onClick={() => (setSearch(""), go({ name: "board", category: id }))}
          >
            {name}
          </NavItem>
        ))}
        <div className="spring" />
        <NavItem active={page.name === "jobs"} onClick={() => (setSearch(""), go({ name: "jobs" }))}>
          <ListChecks size={16} aria-hidden /> Jobs {running > 0 && <span className="count">{running}</span>}
        </NavItem>
        <NavItem active={page.name === "settings"} onClick={() => (setSearch(""), go({ name: "settings" }))}>
          <Gear size={16} aria-hidden /> Settings
        </NavItem>
      </nav>

      <main className={onBoard ? "wall" : "bench"}>
        {problem && (
          <p className="problem" role="alert">
            {problem}
          </p>
        )}
        {onBoard ? (
          <Pegboard tools={shown} limits={limits} files={files} searching={search !== ""} onPick={pick} onClearFiles={() => setFiles([])} />
        ) : page.name === "settings" ? (
          <Settings />
        ) : page.name === "jobs" ? (
          <Jobs title="Jobs" jobs={jobs} tools={tools} onClear={() => api.clearJobs().then(reloadJobs)} />
        ) : (
          tool && (
            <>
              <ToolPage key={tool.id} tool={tool} limits={limits.filter((limit) => limit.tool === tool.id)} files={files} setFiles={setFiles} addFiles={addFiles} onStarted={reloadJobs} />
              <Jobs title="Results" jobs={jobs.filter((job) => job.tool === tool.id)} tools={tools} />
            </>
          )
        )}
      </main>

      {dragging && <div className="drop-hint">{tool ? `Drop to use with ${tool.name}` : "Drop to see what you can do with it"}</div>}

      {welcome && !closing && <Welcome onClose={() => setWelcome(false)} />}

      {closing && (
        <dialog ref={(d) => void (d && !d.open && d.showModal())} onClose={() => setClosing(false)}>
          <h2>Stop running jobs?</h2>
          <p>Closing now stops them. Unfinished results are removed and your original files stay as they are.</p>
          <div className="row">
            <button className="primary" autoFocus onClick={() => setClosing(false)}>
              Keep working
            </button>
            <button onClick={() => api.quit()}>Stop and close</button>
          </div>
        </dialog>
      )}
    </div>
  );
}

function NavItem({ active, onClick, children }: { active: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button className="nav" aria-current={active ? "page" : undefined} onClick={onClick}>
      {children}
    </button>
  );
}
