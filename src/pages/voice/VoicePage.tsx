import { Page, PageHeader, Tabs } from "../../components/ui";
import { LearningPage } from "../../learning/LearningPage";
import type { Go, VoiceTab } from "../../lib/place";
import { ReplyVoicePanel } from "../../phase3/ReplyVoicePanel";
import { ExamplesPanel } from "./ExamplesPanel";
import { GuidePanel } from "./GuidePanel";

interface Props {
  tab: VoiceTab;
  go: Go;
  suggestions: number;
  onSuggestions: (count: number) => void;
}

export function VoicePage({ tab, go, suggestions, onSuggestions }: Props) {
  const connect = () => go({ section: "settings", tab: "models" });
  return (
    <Page>
      <PageHeader title="Voice" />
      <Tabs
        label="Voice"
        active={tab}
        onChange={(next) => go({ section: "voice", tab: next })}
        tabs={[
          { id: "guide", label: "Your voice" },
          { id: "replies", label: "Replies" },
          { id: "examples", label: "Examples" },
          { id: "suggestions", label: suggestions > 0 ? `Suggestions (${suggestions})` : "Suggestions" },
        ]}
      />
      {tab === "guide" && <GuidePanel onConnect={connect} />}
      {tab === "replies" && <ReplyVoicePanel onGoToSettings={connect} />}
      {tab === "examples" && <ExamplesPanel />}
      {tab === "suggestions" && <LearningPage onProposedChange={onSuggestions} />}
    </Page>
  );
}
