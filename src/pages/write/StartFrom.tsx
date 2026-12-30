import { useCallback, useState } from "react";
import { ReadFailure } from "../../components/ReadFailure";
import { btn, btnGhost, danger, EmptyBlock, field, list, LoadingBlock, muted, subTitle } from "../../components/ui";
import { percent, templateBody } from "../../lib/creator";
import { creatorApi } from "../../lib/creatorApi";
import { errorText } from "../../lib/errors";
import { growthApi } from "../../lib/growthApi";
import type { Go } from "../../lib/place";
import type { FormatBlueprint, FormatCandidate, FormatRecord } from "../../lib/types";
import { useLoaded } from "../../lib/useLoaded";
import { asCandidate } from "../discover/LibraryView";
import { useCompose, type Source } from "./compose";
import { FormatEditor } from "./FormatEditor";
import { writeFromPost, writeFromTemplate } from "./help";
import { TemplateMenu } from "./TemplateMenu";

const SHOWN = 4;

interface PickedPost {
  id: string;
  source: Source;
  reason: string;
  candidate: () => Promise<string>;
}

export function templateStat(format: Pick<FormatRecord, "personal_win_rate" | "observed_win_rate">): string {
  if (format.personal_win_rate !== null) return `Worked for you ${percent(format.personal_win_rate)} of the time`;
  if (format.observed_win_rate !== null) return `Worked for others ${percent(format.observed_win_rate)} of the time`;
  return "New";
}

const viralPost = (post: FormatCandidate): PickedPost => ({
  id: post.id,
  source: { handle: post.author_handle, text: post.text },
  reason: post.reasons[0] ?? "Did much better than usual",
  candidate: async () => post.id,
});

async function loadPosts(): Promise<PickedPost[]> {
  const [{ picks }, viral] = await Promise.all([growthApi().libraryPicked(), creatorApi().candidates("pending")]);
  const picked = picks.map((pick) => ({ id: pick.id, source: { handle: pick.handle, text: pick.text }, reason: pick.reason, candidate: () => growthApi().libraryCandidate(asCandidate(pick)) }));
  const best = viral.sort((a, b) => b.virality_score - a.virality_score).map(viralPost);
  return [...picked, ...best].slice(0, SHOWN);
}

function scrollToTop() {
  document.querySelector("main")?.scrollTo({ top: 0 });
}

export function StartFrom({ go }: { go: Go }) {
  const [isAll, setAll] = useState(false);
  const [editing, setEditing] = useState<FormatRecord | "new" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [topic, setTopic] = useState("");
  const { parts, versions } = useCompose();
  const loadFormats = useCallback(() => creatorApi().formats("working", isAll), [isAll]);
  const formats = useLoaded(loadFormats);
  const posts = useLoaded(loadPosts);
  const isWriting = versions.kind === "writing";

  const save = async (blueprint: FormatBlueprint) => {
    await (editing && editing !== "new" ? creatorApi().updateFormat(editing.id, blueprint) : creatorApi().createFormat(blueprint));
    await formats.reload();
  };
  const archive = (format: FormatRecord) =>
    creatorApi()
      .setFormatStatus(format.id, format.status === "archived" ? "active" : "archived")
      .then(formats.reload)
      .catch((e) => setError(errorText(e)));
  const useTemplate = (format: FormatRecord) => {
    writeFromTemplate(format, topic.trim() || parts[0].text.trim());
    scrollToTop();
  };
  const usePost = (post: PickedPost) => {
    writeFromPost(post.source, post.candidate, topic);
    scrollToTop();
  };

  const readError = formats.error ?? posts.error;
  const shown = isAll ? (formats.value ?? []) : (formats.value ?? []).slice(0, SHOWN);

  return (
    <section aria-labelledby="start-from" className="space-y-6">
      <h2 id="start-from" className="text-lg font-semibold">
        Start from
      </h2>
      <input className={field} aria-label="Topic" placeholder="Topic, for example: why we moved our dashboard to one local file" value={topic} onChange={(e) => setTopic(e.target.value)} />
      {readError && <ReadFailure what="the templates and the picked posts" error={readError} reload={() => Promise.all([formats.reload(), posts.reload()])} />}
      {error && (
        <p role="alert" className={`text-sm ${danger}`}>
          {error}
        </p>
      )}

      <div className="space-y-2">
        <h3 className={subTitle}>Templates</h3>
        {!formats.value ? (
          !formats.error && <LoadingBlock label="Loading templates" rows={2} />
        ) : shown.length === 0 ? (
          <EmptyBlock
            title="No templates yet"
            action={
              <button type="button" className={btn} onClick={() => go({ section: "discover", tab: "viral" })}>
                Find viral posts
              </button>
            }
          >
            Templates come from posts that did well.
          </EmptyBlock>
        ) : (
          <ul aria-label="Templates" className={list}>
            {shown.map((format) => (
              <li key={format.id} className="flex items-start justify-between gap-4 py-3.5">
                <div className="min-w-0">
                  <p className="text-sm font-medium">
                    {format.name}
                    <span className={`ml-2 text-xs font-normal ${muted}`}>{format.status === "archived" ? "Archived" : templateStat(format)}</span>
                  </p>
                  <p className={`mt-0.5 line-clamp-2 text-sm ${muted}`}>{templateBody(format)}</p>
                </div>
                <div className="flex shrink-0 items-center gap-1">
                  <TemplateMenu format={format} onEdit={() => setEditing(format)} onArchive={() => void archive(format)} />
                  <button type="button" className={btn} aria-label={`Use ${format.name}`} disabled={isWriting} onClick={() => useTemplate(format)}>
                    Use
                  </button>
                </div>
              </li>
            ))}
          </ul>
        )}
        <div className="-ml-3 flex flex-wrap">
          <button type="button" className={btnGhost} aria-expanded={isAll} onClick={() => setAll((all) => !all)}>
            {isAll ? "Show the best templates" : "All templates"}
          </button>
          <button type="button" className={btnGhost} onClick={() => setEditing("new")}>
            New template
          </button>
        </div>
      </div>

      {posts.value && posts.value.length > 0 && (
        <div className="space-y-2">
          <h3 className={subTitle}>Picked posts</h3>
          <ul aria-label="Picked posts" className={list}>
            {posts.value.map((post) => (
              <li key={post.id} className="flex items-start justify-between gap-4 py-3.5">
                <div className="min-w-0">
                  <p className="text-sm font-medium">
                    @{post.source.handle}
                    <span className={`ml-2 text-xs font-normal ${muted}`}>{post.reason}</span>
                  </p>
                  <p className={`mt-0.5 line-clamp-2 text-sm ${muted}`}>{post.source.text}</p>
                </div>
                <button type="button" className={btn} aria-label={`Use the post of @${post.source.handle}`} disabled={isWriting} onClick={() => usePost(post)}>
                  Use
                </button>
              </li>
            ))}
          </ul>
          <button type="button" className={`${btnGhost} -ml-3`} onClick={() => go({ section: "discover", tab: "viral" })}>
            More posts
          </button>
        </div>
      )}
      {editing && <FormatEditor format={editing === "new" ? null : editing} onSave={save} onClose={() => setEditing(null)} />}
    </section>
  );
}
