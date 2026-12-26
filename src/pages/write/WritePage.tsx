import { ModelProblemNotice } from "../../components/ModelProblemNotice";
import { ReadFailure } from "../../components/ReadFailure";
import { Page, PageHeader, Tabs } from "../../components/ui";
import { savedEntries } from "../../lib/creator";
import { creatorApi } from "../../lib/creatorApi";
import type { Go, WriteTab } from "../../lib/place";
import type { CreatorSettings, OgcDraft } from "../../lib/types";
import { useLoaded } from "../../lib/useLoaded";
import { p3 } from "../../phase3/api";
import { compose } from "./compose";
import { Composer } from "./Composer";
import { DraftsPanel } from "./DraftsPanel";
import { QueuePanel } from "./QueuePanel";
import { StartFrom } from "./StartFrom";
import { VersionsList } from "./VersionsList";

const EVENTS = ["publish:update"];
const DEFAULTS: CreatorSettings = { similarity_threshold: 0.5, max_chars: 280, thread_delay_sec: 60 };

const loadQueue = () => creatorApi().queueList();
const loadSaves = () => creatorApi().savesList();
const loadSettings = () => creatorApi().settings();
const loadProblem = () => p3.taskProblem("ogc_generation");

const withCount = (label: string, count: number) => (count > 0 ? `${label} (${count})` : label);

export function WritePage({ tab, go }: { tab: WriteTab; go: Go }) {
  const queue = useLoaded(loadQueue, EVENTS);
  const saves = useLoaded(loadSaves, EVENTS);
  const settings = useLoaded(loadSettings);
  const model = useLoaded(loadProblem);
  const threads = new Set(queue.value?.map((item) => item.thread_id ?? item.id));

  const reload = async () => {
    await Promise.all([queue.reload(), saves.reload(), ...(settings.error ? [settings.reload()] : [])]);
  };
  const change = (next: WriteTab) => {
    void reload();
    go({ section: "write", tab: next });
  };
  const edit = async (drafts: OgcDraft[]) => {
    await compose().open(drafts);
    change("write");
  };
  const error = queue.error ?? saves.error ?? settings.error;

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
      {tab === "write" && (
        <div className="space-y-8">
          <Composer settings={settings.value ?? DEFAULTS} go={go} onLeft={() => void reload()} />
          {model.value && <ModelProblemNotice problem={model.value} go={go} onChecked={model.reload} />}
          <VersionsList go={go} />
          <StartFrom go={go} />
        </div>
      )}
      {tab === "queue" && (queue.value || !queue.error) && <QueuePanel items={queue.value} similarityLimit={(settings.value ?? DEFAULTS).similarity_threshold} onChanged={reload} onEdit={edit} onWrite={() => change("write")} />}
      {tab === "drafts" && (saves.value || !saves.error) && <DraftsPanel items={saves.value} onChanged={reload} onEdit={edit} onWrite={() => change("write")} />}
    </Page>
  );
}
