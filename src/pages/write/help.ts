import { creatorApi } from "../../lib/creatorApi";
import { researchApi, type ResearchRun } from "../../lib/researchApi";
import type { AssistKind, FormatRecord } from "../../lib/types";
import { compose, type StartFromPost } from "./compose";
import type { Part } from "./parts";

const PLAIN_POST = {
  name: "Plain post",
  archetype: "other",
  hook_formula: "Start with the point",
  structural_pattern: "The point, then one concrete detail",
  skeleton: "{point}\n\n{detail}",
  slots: [
    { key: "point", label: "The point", hint: "" },
    { key: "detail", label: "One concrete detail", hint: "" },
  ],
  media_hint: "",
};

export async function bestFormatId(topic: string): Promise<string> {
  const api = creatorApi();
  const [match] = topic.trim() ? await api.matchFormats(topic) : [];
  if (match) return match.format_id;
  const [first] = await api.formats("working", false);
  return (first ?? (await api.createFormat(PLAIN_POST))).id;
}

function ask(kind: AssistKind, label: string, topic: string, text: string | null, place?: number) {
  void compose().begin({
    label,
    source: null,
    asThread: kind === "thread_outline",
    place,
    make: async (wish) => creatorApi().assist(await bestFormatId(topic), kind, topic, text, wish),
  });
}

export const askForHooks = ({ text, place }: Part) => ask("hooks", "Hook ideas", text, null, place);
export const askForOutline = (topic: string) => ask("thread_outline", "Thread plans", topic, null);
export const askForRewrite = ({ text, place }: Part) => ask("rewrite", "Better versions", "", text, place);

export function writeFromTemplate(format: Pick<FormatRecord, "id" | "name">, topic: string): void {
  void compose().begin({
    label: format.name,
    source: null,
    asThread: false,
    make: (wish) => creatorApi().generate(format.id, topic, wish),
  });
}

export function writeFromResearch(run: ResearchRun, index: number): void {
  void compose().begin({
    label: run.formats[index].name,
    source: null,
    asThread: false,
    make: async (wish) => creatorApi().generate((await researchApi().template(run.id, index)).id, run.terms.join(", "), wish),
  });
}

export const writeFromPost: StartFromPost = (source, candidate, topic = "") => {
  void compose().begin({
    label: source.handle ? `From @${source.handle}` : "From your post",
    source,
    asThread: false,
    make: async (wish) => creatorApi().variation(await candidate(), topic, wish),
  });
};
