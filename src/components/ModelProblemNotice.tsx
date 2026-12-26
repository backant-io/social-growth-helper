import { useState } from "react";
import { api } from "../lib/api";
import { errorText } from "../lib/errors";
import type { Go } from "../lib/place";
import { modelHelp } from "../phase3/scoutHelp";
import { ScoutHelpNotice } from "../phase3/ScoutHelpNotice";
import type { ModelProblem } from "../phase3/types";

export function ModelProblemNotice({ problem, go, onChecked }: { problem: ModelProblem; go: Go; onChecked: () => Promise<unknown> }) {
  const [isBusy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const help = modelHelp(problem);
  const check = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.llmHealthCheckProvider(problem.account_id);
      await onChecked();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  return <ScoutHelpNotice help={error ? { ...help, message: error } : help} busy={isBusy} onStep={() => (problem.fix === "open_models" ? go({ section: "settings", tab: "models" }) : void check())} />;
}
