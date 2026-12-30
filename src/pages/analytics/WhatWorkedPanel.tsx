import { useState, type ReactNode } from "react";
import { NotRead, ReadFailure } from "../../components/ReadFailure";
import { btn, btnGhost, danger, Disclosure, EmptyBlock, link, list, muted } from "../../components/ui";
import { creatorApi } from "../../lib/creatorApi";
import { errorText } from "../../lib/errors";
import { ago, compactCount, scoreLabel, type OwnPost, type WhatWorked } from "../../lib/growth";
import { growthApi } from "../../lib/growthApi";
import type { Go } from "../../lib/place";
import { researchApi, type Learned, type MetaStat, type TemplateStat } from "../../lib/researchApi";
import { useLoaded } from "../../lib/useLoaded";
import { writeFromPost, writeFromTemplate } from "../write/help";

const POSTS_NEEDED = 3;
const EVENTS = ["analytics:updated"];
const loadWorked = () => growthApi().whatWorked();
const loadLearned = () => researchApi().learned();

const times = (n: number) => `${n} ${n === 1 ? "time" : "times"}`;

export function postSignal(p: OwnPost): string {
  return [scoreLabel(p.score), p.impressions === null ? null : `${compactCount(p.impressions)} views`, p.replies === null ? null : `${p.replies} ${p.replies === 1 ? "reply" : "replies"}`, p.template_name].filter(Boolean).join(" · ");
}

export function metaSignal(m: MetaStat): string {
  if (m.hit_rate === null) return m.uses > 0 ? `Used ${times(m.uses)}, too early to tell` : "Not used in a sent reply yet";
  return `${m.hits} of ${m.measured} replies did better than your usual${m.suggest_retire ? ". You can stop using it" : ""}`;
}

export function templateSignal(t: TemplateStat): string {
  if (t.win_rate === null) return `Used ${times(t.uses)}, no numbers yet`;
  return `${Math.round(t.win_rate * 100)}% of ${times(t.uses)} did better than your usual${t.suggest_retire ? ". You can stop using it" : ""}`;
}

export function missingPostsLine({ mature_posts }: Pick<WhatWorked, "mature_posts">): string | null {
  const missing = POSTS_NEEDED - mature_posts;
  if (missing <= 0) return null;
  return `This page compares your own posts. It needs ${missing} more ${missing === 1 ? "post" : "posts"} that ${missing === 1 ? "is" : "are"} one day old.`;
}

function Block({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section aria-label={title} className="space-y-2">
      <h2 className="text-base font-semibold">{title}</h2>
      {children}
    </section>
  );
}

function PostRow({ post, children }: { post: OwnPost; children?: ReactNode }) {
  return (
    <li className="flex flex-wrap items-start justify-between gap-x-4 gap-y-2 py-3.5">
      <div className="min-w-0 flex-1 basis-72">
        <p className="line-clamp-3 text-[15px] leading-[1.45]">{post.text}</p>
        <p className={`mt-1 text-sm ${muted}`}>
          {postSignal(post)}
          {" · "}
          <a className={link} href={post.url} target="_blank" rel="noreferrer">
            {post.posted_at ? ago(post.posted_at) : "View on X"}
          </a>
        </p>
      </div>
      {children}
    </li>
  );
}

interface StatItem {
  id: string;
  name: string;
  signal: string;
  setRetired: (retired: boolean) => Promise<Learned>;
}

function StatRows({ items, action, isBusy, onAct }: { items: StatItem[]; action: string; isBusy: boolean; onAct: (item: StatItem) => void }) {
  return (
    <ul className={list}>
      {items.map((item) => (
        <li key={item.id} className="flex items-start justify-between gap-4 py-3">
          <div className="min-w-0">
            <p className="text-sm font-medium">{item.name}</p>
            <p className={`mt-0.5 text-sm ${muted}`}>{item.signal}</p>
          </div>
          <button type="button" className={btnGhost} disabled={isBusy} onClick={() => onAct(item)}>
            {action}
          </button>
        </li>
      ))}
    </ul>
  );
}

export function WhatWorkedPanel({ go }: { go: Go }) {
  const worked = useLoaded(loadWorked, EVENTS);
  const learned = useLoaded(loadLearned, EVENTS);
  const [isBusy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const read = { what: "your results", error: worked.error ?? learned.error, reload: async () => void (await Promise.all([worked.reload(), learned.reload()])) };
  if (!worked.value || !learned.value) return <NotRead {...read} />;

  const { patterns, worked: good, didnt } = worked.value;
  const metas = learned.value.metas.map((m) => ({ ...m, signal: metaSignal(m), setRetired: (retired: boolean) => researchApi().retireMeta(m.id, retired) }));
  const templates = learned.value.templates.map((t) => ({ ...t, signal: templateSignal(t), setRetired: (retired: boolean) => researchApi().retireTemplate(t.id, retired) }));
  const retired = [...metas, ...templates].filter((item) => item.retired);
  const missing = missingPostsLine(worked.value);
  const openWrite = () => go({ section: "write", tab: "write" });

  const run = async (work: () => Promise<string | null>) => {
    setBusy(true);
    setError(null);
    setNote(null);
    try {
      setNote(await work());
      await learned.reload();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const retire = (item: StatItem) => void run(async () => (await item.setRetired(true), null));
  const restore = (item: StatItem) => void run(async () => (await item.setRetired(false), null));
  const makeTemplate = (post: OwnPost) =>
    void run(async () => {
      const { format } = await creatorApi().extract(await growthApi().ownPostCandidate(post.platform_post_id));
      return `New template: ${format.name}`;
    });
  const writeFrom = (post: OwnPost) => {
    writeFromPost({ handle: null, text: post.text }, () => growthApi().ownPostCandidate(post.platform_post_id));
    openWrite();
  };

  return (
    <div role="tabpanel" aria-label="What worked" className="space-y-8">
      {read.error && <ReadFailure {...read} error={read.error} />}
      {error && (
        <p role="alert" className={`text-sm ${danger}`}>
          {error}
        </p>
      )}
      {note && (
        <p role="status" className="text-sm">
          {note}
        </p>
      )}
      {missing && (
        <EmptyBlock
          title="Not enough posts yet"
          action={
            <button type="button" className={btn} onClick={openWrite}>
              Write a post
            </button>
          }
        >
          {missing}
        </EmptyBlock>
      )}
      {!missing && patterns.length > 0 && (
        <Block title="Patterns in your posts">
          <ul className={list}>
            {patterns.map(({ text, template_id: templateId }) => (
              <li key={text} className="flex items-center justify-between gap-4 py-3 text-[15px]">
                {text}
                {templateId && (
                  <button
                    type="button"
                    className={btn}
                    onClick={() => {
                      writeFromTemplate({ id: templateId, name: "Your best template" }, "");
                      openWrite();
                    }}
                  >
                    Write from this
                  </button>
                )}
              </li>
            ))}
          </ul>
        </Block>
      )}
      {!missing && good.length > 0 && (
        <Block title="Did better than your usual">
          <ul className={list}>
            {good.map((post) => (
              <PostRow key={post.platform_post_id} post={post}>
                <span className="flex gap-1">
                  <button type="button" className={btnGhost} disabled={isBusy} onClick={() => makeTemplate(post)}>
                    Make a template
                  </button>
                  <button type="button" className={btn} onClick={() => writeFrom(post)}>
                    Write from this
                  </button>
                </span>
              </PostRow>
            ))}
          </ul>
        </Block>
      )}
      {!missing && didnt.length > 0 && (
        <Block title="Did worse than your usual">
          <ul className={list}>
            {didnt.map((post) => (
              <PostRow key={post.platform_post_id} post={post} />
            ))}
          </ul>
        </Block>
      )}
      {metas.some((m) => !m.retired) && (
        <Block title="Reply structures">
          <StatRows items={metas.filter((m) => !m.retired)} action="Stop using" isBusy={isBusy} onAct={retire} />
        </Block>
      )}
      {templates.some((t) => !t.retired) && (
        <Block title="Templates">
          <StatRows items={templates.filter((t) => !t.retired)} action="Stop using" isBusy={isBusy} onAct={retire} />
        </Block>
      )}
      {retired.length > 0 && (
        <Disclosure summary={`Not in use (${retired.length})`}>
          <StatRows items={retired} action="Use again" isBusy={isBusy} onAct={restore} />
        </Disclosure>
      )}
    </div>
  );
}
