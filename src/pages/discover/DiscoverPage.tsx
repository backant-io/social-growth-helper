import { Page, PageHeader, Tabs } from "../../components/ui";
import type { DiscoverTab, Go } from "../../lib/place";
import type { ResearchRun } from "../../lib/researchApi";
import type { StartFromPost } from "../write/compose";
import { writeFromPost, writeFromResearch } from "../write/help";
import { LibraryView } from "./LibraryView";
import { ProfilesView } from "./ProfilesView";
import { ResearchView } from "./ResearchView";
import { ViralPostsView } from "./ViralPostsView";

export function DiscoverPage({ tab, go }: { tab: DiscoverTab; go: Go }) {
  const onStart: StartFromPost = (source, candidate) => {
    writeFromPost(source, candidate);
    go({ section: "write", tab: "write" });
  };
  const writeFromFormat = (run: ResearchRun, index: number) => {
    writeFromResearch(run, index);
    go({ section: "write", tab: "write" });
  };
  const openSettings = () => go({ section: "settings", tab: "general" });
  return (
    <Page>
      <PageHeader title="Discover" />
      <Tabs
        label="Discover"
        active={tab}
        onChange={(next) => go({ section: "discover", tab: next })}
        tabs={[
          { id: "viral", label: "Viral posts" },
          { id: "library", label: "Library" },
          { id: "profiles", label: "Profiles" },
          { id: "research", label: "Research" },
        ]}
      />
      {tab === "viral" && <ViralPostsView onStart={onStart} />}
      {tab === "library" && <LibraryView onStart={onStart} />}
      {tab === "profiles" && <ProfilesView onStart={onStart} onOpenSettings={openSettings} />}
      {tab === "research" && <ResearchView onWrite={writeFromFormat} onScout={() => go({ section: "scout", setup: true })} onConnect={() => go({ section: "settings", tab: "models" })} />}
    </Page>
  );
}
