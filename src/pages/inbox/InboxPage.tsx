import { Page, PageHeader, Tabs } from "../../components/ui";
import type { Go, InboxTab } from "../../lib/place";
import { MessagesPanel } from "./MessagesPanel";
import { RepliesPanel } from "./RepliesPanel";

export function InboxPage({ tab, go, onChanged }: { tab: InboxTab; go: Go; onChanged: () => void }) {
  return (
    <Page>
      <PageHeader title="Inbox" />
      <Tabs
        label="Inbox"
        active={tab}
        onChange={(next) => go({ section: "inbox", tab: next })}
        tabs={[
          { id: "replies", label: "Replies" },
          { id: "messages", label: "Messages" },
        ]}
      />
      {tab === "replies" ? <RepliesPanel go={go} onChanged={onChanged} /> : <MessagesPanel go={go} />}
    </Page>
  );
}
