import { ExternalLink } from "lucide-react";
import { useEffect, useState } from "react";
import { api, failure } from "./api";

/** Only opens when somebody asks for it. The app never asks for money by itself. */
export function Donate({ onClose }: { onClose: () => void }) {
  const [ways, setWays] = useState<string[]>([]);
  const [problem, setProblem] = useState("");
  const fail = (error: unknown) => setProblem(failure(error).message);
  useEffect(() => void api.donationWays().then(setWays, fail), []);
  return (
    <dialog ref={(d) => void (d && !d.open && d.showModal())} onClose={onClose}>
      <h2>Support Open Tool Shed</h2>
      <p>The app is free, without ads or accounts. If it saves you time, you can give something back. Every tool stays free either way.</p>
      <div className="ways">
        {ways.map((way) => (
          <button key={way} className="primary row" onClick={() => void api.donate(way).catch(fail)}>
            {way} <ExternalLink size={16} aria-hidden />
          </button>
        ))}
      </div>
      {problem && <p className="problem">{problem}</p>}
      <div className="row">
        <button onClick={(event) => event.currentTarget.closest("dialog")?.close()}>Close</button>
        <span className="soft">Opens in your browser.</span>
      </div>
    </dialog>
  );
}
