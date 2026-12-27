import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { Heart, Languages, ListChecks, Search, Settings as Gear } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { accepts, api, failure, fileName, isFinished, reasonAgainst, type Category, type Hit, type Job, type Limit, type Tool } from "./api";
import { saveLook, saveUsed, savedLook } from "./goals";
import { Donate } from "./Donate";
import { Home } from "./Home";
import { LANGUAGES, loadLanguage, localNames, mark, savedLanguage, simplify, t, type Language } from "./language";
import { Jobs } from "./Jobs";
import { Settings } from "./Settings";
import { ToolPage } from "./ToolPage";
import { Results } from "./ToolRow";
import { Welcome } from "./Assistants";

export const CATEGORIES: [Category, string][] = [
  ["video", mark("Video")],
  ["audio", mark("Audio")],
  ["images", mark("Images")],
  ["pdf", mark("PDF")],
  ["download", mark("Download")],
  ["developer", mark("Developer")],
];

type Page = { name: "board"; category?: Category } | { name: "tool"; id: string; link: string } | { name: "jobs" } | { name: "settings" };

export function App() {
  const [tools, setTools] = useState<Tool[]>([]);
  const [limits, setLimits] = useState<Limit[]>([]);
  const [jobs, setJobs] = useState<Job[]>([]);
  const [page, setPage] = useState<Page>({ name: "board" });
  const [search, setSearch] = useState("");
  const [hits, setHits] = useState<Hit[]>([]);
  const [active, setActive] = useState(0);
  const [look, setLook] = useState(savedLook);
  // The texts are already loaded when this changes. Setting it draws everything again.
  const [language, setLanguage] = useState(savedLanguage);
  const [files, setFiles] = useState<string[]>([]);
  const [dragging, setDragging] = useState(false);
  const [closing, setClosing] = useState(false);
  const [welcome, setWelcome] = useState(false);
  const [donating, setDonating] = useState(false);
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
        setProblem(bad.length > 0 ? t("{files} can't be used with {tool}.", { files: bad.map(fileName).join(", "), tool: t(tool.name) }) : "");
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
      const pasted = search.trim();
      setPage({ name: "tool", id, link: /^(https?:\/\/|www\.)\S+$/i.test(pasted) ? pasted : "" });
      setSearch("");
      setProblem("");
    },
    [search],
  );

  const category = page.name === "board" ? page.category : undefined;
  const shown = useMemo(
    () => tools.filter((t) => (!category || t.category === category) && (files.length === 0 || accepts(t, files))),
    [tools, category, files],
  );

  useEffect(() => {
    let current = true;
    void api.search(simplify(search), localNames(tools)).then((found) => {
      // A slower answer to an older search doesn't count any more.
      if (current) (setHits(found), setActive(0));
    });
    return () => void (current = false);
  }, [search, tools, language]);
  const results = (likely: boolean) =>
    hits.filter((hit) => hit.likely === likely).flatMap((hit) => tools.find((t) => t.id === hit.tool && (files.length === 0 || accepts(t, files))) ?? []);
  const [found, likely] = [results(false), results(true)];
  const usable = [...found, ...likely].filter((t) => !reasonAgainst(t, limits));

  const changeLanguage = async (next: Language) => {
    await loadLanguage(next);
    setLanguage(next);
  };

  const onSearchKey = (event: React.KeyboardEvent) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (step && usable.length > 0) {
      event.preventDefault();
      setActive((active + step + usable.length) % usable.length);
    } else if (event.key === "Enter" && search && usable[active]) {
      // Otherwise the tool's text box, which gets the focus, receives this Enter as well.
      event.preventDefault();
      pick(usable[active].id);
    }
  };

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.ctrlKey && event.key.toLowerCase() === "k") {
        event.preventDefault();
        searchBox.current?.select();
      } else if (event.key === "Escape" && !closing && !welcome && !donating) {
        setSearch("");
        go({ name: "board" });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [go, closing, welcome, donating]);

  const running = jobs.filter((job) => !isFinished(job)).length;
  const searching = search.trim() !== "";
  const onWall = page.name === "board" && look === "wall" && !searching;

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
            placeholder={t("Find a tool")}
            aria-label={t("Find a tool")}
            title={t("Say what you want to do, or paste a link (Ctrl+K)")}
            onChange={(e) => setSearch(e.target.value)}
            onKeyDown={onSearchKey}
          />
        </label>
        <NavItem active={page.name === "board" && !page.category} onClick={() => go({ name: "board" })}>
          {t("Home")}
        </NavItem>
        {CATEGORIES.map(([id, name]) => (
          <NavItem
            key={id}
            active={(page.name === "board" && page.category === id) || tool?.category === id}
            onClick={() => (setSearch(""), go({ name: "board", category: id }))}
          >
            {t(name)}
          </NavItem>
        ))}
        <div className="spring" />
        <NavItem active={page.name === "jobs"} onClick={() => (setSearch(""), go({ name: "jobs" }))}>
          <ListChecks size={16} aria-hidden /> {t("Jobs")} {running > 0 && <span className="count">{running}</span>}
        </NavItem>
        <div className="pair">
          <NavItem active={page.name === "settings"} onClick={() => (setSearch(""), go({ name: "settings" }))}>
            <Gear size={16} aria-hidden /> {t("Settings")}
          </NavItem>
          <label className="language" title={t("Language")}>
            <Languages size={18} aria-hidden />
            <select aria-label={t("Language")} value={language} onChange={(e) => void changeLanguage(e.target.value as Language)}>
              {LANGUAGES.map(([code, name]) => (
                <option key={code} value={code}>
                  {name}
                </option>
              ))}
            </select>
          </label>
        </div>
        <NavItem active={false} onClick={() => setDonating(true)}>
          <Heart size={16} className="heart" aria-hidden /> {t("Donate")}
        </NavItem>
      </nav>

      <main className={onWall ? "wall" : "bench"}>
        {problem && (
          <p className="problem" role="alert">
            {t(problem)}
          </p>
        )}
        {searching ? (
          <Results found={found} likely={likely} active={usable[active]?.id} limits={limits} onPick={pick} />
        ) : page.name === "board" ? (
          <Home
            look={look}
            setLook={(next) => (setLook(next), saveLook(next))}
            tools={shown}
            limits={limits}
            files={files}
            category={category}
            onPick={pick}
            onFiles={addFiles}
            onClearFiles={() => setFiles([])}
          />
        ) : page.name === "settings" ? (
          <Settings />
        ) : page.name === "jobs" ? (
          <Jobs title={t("Jobs")} jobs={jobs} tools={tools} onClear={() => api.clearJobs().then(reloadJobs)} />
        ) : (
          tool && (
            <>
              <ToolPage key={tool.id} tool={tool} limits={limits.filter((limit) => limit.tool === tool.id)} link={page.name === "tool" ? page.link : ""} files={files} setFiles={setFiles} addFiles={addFiles} onStarted={() => (saveUsed(tool.id), void reloadJobs())} />
              <Jobs title={t("Results")} jobs={jobs.filter((job) => job.tool === tool.id)} tools={tools} />
            </>
          )
        )}
      </main>

      {dragging && <div className="drop-hint">{tool ? t("Drop to use with {tool}", { tool: t(tool.name) }) : t("Drop to see what you can do with it")}</div>}

      {donating && !closing && <Donate onClose={() => setDonating(false)} />}

      {welcome && !closing && <Welcome onClose={() => setWelcome(false)} />}

      {closing && (
        <dialog ref={(d) => void (d && !d.open && d.showModal())} onClose={() => setClosing(false)}>
          <h2>{t("Stop running jobs?")}</h2>
          <p>{t("Closing now stops them. Unfinished results are removed and your original files stay as they are.")}</p>
          <div className="row">
            <button className="primary" autoFocus onClick={() => setClosing(false)}>
              {t("Keep working")}
            </button>
            <button onClick={() => api.quit()}>{t("Stop and close")}</button>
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
