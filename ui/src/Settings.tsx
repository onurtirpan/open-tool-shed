import { getVersion } from "@tauri-apps/api/app";
import { open } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { api, failure, type Engine } from "./api";
import { Assistants } from "./Assistants";
import { t } from "./language";

export function Settings() {
  const [outDir, setOutDir] = useState<string | null>(null);
  const [engines, setEngines] = useState<Engine[] | null>(null);
  const [license, setLicense] = useState("");
  const [version, setVersion] = useState("");
  const [message, setMessage] = useState("");
  const [updating, setUpdating] = useState(false);
  const fail = (error: unknown) => setMessage(failure(error).message);

  useEffect(() => {
    api.settings().then((settings) => setOutDir(settings.outDir), fail);
    api.engines().then(setEngines, fail);
    getVersion().then(setVersion, fail);
  }, []);

  const saveTo = (dir: string | null) => api.setOutDir(dir).then((settings) => setOutDir(settings.outDir), fail);
  const choose = async () => {
    const dir = await open({ directory: true });
    if (dir) await saveTo(dir);
  };
  const update = async () => {
    setUpdating(true);
    setMessage("");
    try {
      setMessage(t("The downloader is up to date ({version}).", { version: await api.updateDownloader() }));
      setEngines(await api.engines());
    } catch (error) {
      fail(error);
    }
    setUpdating(false);
  };

  return (
    <div className="settings">
      <h1>{t("Settings")}</h1>
      {message && (
        <p className="note" role="status">
          {t(message)}
        </p>
      )}

      <h2>{t("Where results go")}</h2>
      <p>{outDir ? <bdi>{outDir}</bdi> : t("Next to the original file. Downloads and QR codes go to your Downloads folder.")}</p>
      <div className="row">
        <button onClick={() => void choose()}>{t("Choose a folder")}</button>
        {outDir && <button onClick={() => void saveTo(null)}>{t("Save next to the original")}</button>}
      </div>

      <h2>{t("AI assistants and terminal")}</h2>
      <Assistants />

      <h2>{t("Downloader")}</h2>
      <p>{t("Video sites change often. If a download fails, get the newest version of yt-dlp here.")}</p>
      <button disabled={updating} onClick={() => void update()}>
        {updating ? t("Updating") : t("Update downloader")}
      </button>

      <h2>{t("Built with")}</h2>
      <p>{t("These free programs do the heavy work. The app compares them with their checksums each time you open this page.")}</p>
      <table>
        <thead>
          <tr>
            <th>{t("Program")}</th>
            <th>{t("Version")}</th>
            <th>{t("License")}</th>
            <th>{t("Check")}</th>
          </tr>
        </thead>
        <tbody>
          {(engines ?? []).map((engine) => (
            <tr key={engine.name}>
              <td title={engine.source}>{engine.name}</td>
              <td>{engine.version}</td>
              <td>{engine.license}</td>
              <td className={engine.ok ? undefined : "bad"}>{engine.ok ? t("Intact") : t("Damaged, reinstall the app")}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {engines === null && <p className="soft">{t("Checking")}</p>}

      <h2>{t("Privacy")}</h2>
      <p>{t("Your files stay on this PC. The app only goes online to download a video you ask for, to update the downloader and to get the AI model of a tool that says it needs one.")}</p>

      <h2>{t("License")}</h2>
      <p>Open Tool Shed {version}. {t("Free to use, also at work. It may not be sold, and improvements have to be shared. It comes as is, without any warranty.")}</p>
      <div className="row">
        {!license && <button onClick={() => void api.license().then(setLicense, fail)}>{t("Read the license")}</button>}
        <button onClick={() => void api.openThirdPartyLicenses().catch(fail)}>{t("Licenses of everything inside")}</button>
      </div>
      {license && <pre dir="ltr">{license}</pre>}
    </div>
  );
}
