import { useRef, useState } from "react";
import { command } from "./bridge";
import "./versions.css";

type Version = { sha: string; label: string };
type Reply = { current: Version; candidate?: Version; choices: Version[]; message?: string; done?: boolean };

export function useCoreVersions(enabled: boolean, canStart: boolean, start: () => void) {
  const modal = useRef<HTMLDialogElement>(null);
  const [history, setHistory] = useState(false);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<Reply>();
  const [error, setError] = useState("");
  const [selected, select] = useState("");
  async function run(action: string) {
    const switching = action === "apply" || action === "rollback";
    if (!switching) setHistory(action === "history");
    setBusy(true);
    setError("");
    modal.current?.showModal();
    try {
      const data = await command<Reply>("launcher_core_versions", {
        action, current: result?.current.sha ?? "", target: selected,
      });
      if (data.done) modal.current?.close();
      else {
        select(data.choices[0]?.sha ?? "");
        setResult(data);
      }
    } catch (e) {
      setResult(undefined);
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return {
    buttons: enabled && <>
      <button className="version-action" onClick={() => void run("check")}>检查核心更新</button>
      <button className="version-action" onClick={() => void run("history")}>版本回退</button>
    </>,
    dialog: <dialog className="versions" ref={modal} onCancel={e => { if (busy) e.preventDefault(); }}>
      <h2>{history ? "版本回退" : "检查核心更新"}</h2>
      {busy ? <p role="status">正在处理，请稍候…</p> : <>
        {error && <p role="alert">{error}</p>}
        {result && <>
          <p>当前版本　{result.current.label}</p>
          {result.candidate && <p>仓库版本　{result.candidate.label}</p>}
          {history && (result.choices.length ?
            <label>选择本地历史版本<select value={selected} onChange={e => select(e.target.value)}>
              {result.choices.map(v => <option key={v.sha} value={v.sha}>{v.label}</option>)}
            </select></label> : <p>暂无可回退版本。首次切换后会保留原版本。</p>)}
          <p>{result.message || (history ? "仅切换代码，配置和统计数据库不会回退。" : "更新前会保留当前版本，方便离线回退。")}</p>
        </>}
        <footer>
          <button onClick={() => modal.current?.close()}>返回</button>
          {canStart && <button onClick={() => { modal.current?.close(); start(); }}>直接启动</button>}
          {!!result?.choices.length && <button className="confirm" disabled={!enabled || !selected}
            onClick={() => void run(history ? "rollback" : "apply")}>
            {history ? "回退并启动" : "更新并启动"}
          </button>}
        </footer>
      </>}
    </dialog>,
  };
}
