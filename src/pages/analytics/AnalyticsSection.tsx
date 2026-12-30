import { AnalyticsPage } from "../../analytics/AnalyticsPage";
import { Page, PageHeader, Tabs } from "../../components/ui";
import type { AnalyticsTab, Go } from "../../lib/place";
import { WhatWorkedPanel } from "./WhatWorkedPanel";

export function AnalyticsSection({ tab, go }: { tab: AnalyticsTab; go: Go }) {
  const tabs = (
    <Tabs
      label="Analytics"
      active={tab}
      onChange={(next) => go({ section: "analytics", tab: next })}
      tabs={[
        { id: "numbers", label: "Numbers" },
        { id: "worked", label: "What worked" },
      ]}
    />
  );
  if (tab === "numbers") return <AnalyticsPage go={go} tabs={tabs} />;
  return (
    <Page wide>
      <PageHeader title="Analytics" />
      {tabs}
      <WhatWorkedPanel go={go} />
    </Page>
  );
}
