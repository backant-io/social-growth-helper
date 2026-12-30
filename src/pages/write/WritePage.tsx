import { useState } from "react";
import { ModelProblemNotice } from "../../components/ModelProblemNotice";
import { ReadFailure } from "../../components/ReadFailure";
import { Notice, Page, PageHeader, Tabs } from "../../components/ui";
import { savedEntries } from "../../lib/creator";
import { creatorApi } from "../../lib/creatorApi";
import { errorText } from "../../lib/errors";
import type { Go, WriteTab } from "../../lib/place";
import { THREAD_EVENT } from "../../lib/threadProgress";
import type { CreatorSettings, OgcDraft } from "../../lib/types";
import { EACH_30_SECONDS, useLoaded } from "../../lib/useLoaded";
import { p3 } from "../../phase3/api";
import { compose } from "./compose";
import { Composer } from "./Composer";
import { DraftsPanel } from "./DraftsPanel";
import { QueuePanel } from "./QueuePanel";
import { StartFrom } from "./StartFrom";
import { loadQueueToPost, ThreadsOnTheWay, useThreads } from "./ThreadsOnTheWay";
import { VersionsList } from "./VersionsList";

const EVENTS = ["publish:update"];
const QUEUE_EVENTS = [...EVENTS, THREAD_EVENT, EACH_30_SECONDS];
const DEFAULTS: CreatorSettings = { similarity_threshold: 0.5, max_chars: 280, thread_delay_sec: 60 };

const loadSaves = () => creatorApi().savesList();
const loadSettings = () => creatorApi().settings();
const loadProblem = () => p3.taskProblem("ogc_generation");

const withCount = (label: string, count: number) => (count > 0 ? `${label} (${count})` : label);

export function WritePage({ tab, go }: { tab: WriteTab; go: Go }) {
  const queue = useLoaded(loadQueueToPost, QUEUE_EVENTS);
  const onTheWay = useThreads();
  const saves = useLoaded(loadSaves, EVENTS);
  const settings = useLoaded(loadSettings);
  const model = useLoaded(loadProblem);
  const [settingError, setSettingError] = useState<string | null>(null);
  const threads = new Set(queue.value?.map((item) => item.thread_id ?? item.id));

  const reload = async () => {
    await Promise.all([queue.reload(), onTheWay.reload(), saves.reload(), ...(settings.error ? [settings.reload()] : [])]);
  };
  const change = (next: WriteTab) => {
    void reload();
    go({ section: "write", tab: next });
  };
  const edit = async (drafts: OgcDraft[]) => {
    await compose().open(drafts);
    change("write");
  };
  const setWait = (seconds: number) => {
    setSettingError(null);
    void loadSettings()
      .then((stored) => creatorApi().saveSettings({ ...stored, thread_delay_sec: seconds }))
      .then(settings.put)
      .catch((e) => setSettingError(errorText(e)));
  };
  const error = queue.error ?? onTheWay.error ?? saves.error ?? settings.error;

  return (
    <Page>
      <PageHeader title="Write" />
      <Tabs
        label="Write"
        active={tab}
        onChange={change}
        tabs={[
          { id: "write", label: "Write" },
          { id: "queue", label: withCount("Queue", threads.size) },
          { id: "drafts", label: withCount("Drafts", savedEntries(saves.value ?? []).length) },
        ]}
      />
      {error && <ReadFailure what="your drafts and your queue" error={error} reload={reload} />}
      {settingError && <Notice tone="error">{settingError}</Notice>}
      <ThreadsOnTheWay threads={onTheWay} />
      {tab === "write" && (
        <div className="space-y-8">
          <Composer settings={settings.value ?? DEFAULTS} go={go} onLeft={() => void reload()} onWait={settings.value ? setWait : null} />
          {model.value && <ModelProblemNotice problem={model.value} go={go} onChecked={model.reload} />}
          <VersionsList go={go} />
          <StartFrom go={go} />
        </div>
      )}
      {tab === "queue" && (queue.value || !queue.error) && <QueuePanel items={queue.value} settings={settings.value ?? DEFAULTS} onChanged={reload} onEdit={edit} onWrite={() => change("write")} />}
      {tab === "drafts" && (saves.value || !saves.error) && <DraftsPanel items={saves.value} onChanged={reload} onEdit={edit} onWrite={() => change("write")} />}
    </Page>
  );
}
