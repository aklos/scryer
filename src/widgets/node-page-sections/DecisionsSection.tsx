/**
 * The decision records (ADRs) a later reader needs on a node: what went wrong
 * or was weighed, what was chosen, what that costs. Each is one file under
 * `docs/decisions/`, living on the lowest node covering the files it applies
 * to; a node lists its own, then those it inherits from the nodes around it,
 * nearest first, each a link to its home. A person or an agent adds, amends or
 * deletes one in place. Deleting is one click with Undo: an agent's bad
 * decision, applied everywhere, is exactly what someone needs to remove fast.
 */

import { useState, type ReactNode } from "react";
import { ChevronRight, Pencil, Plus, Trash2 } from "lucide-react";
import type { DecisionDraft, Editor } from "../../entities/model/editor";
import type { Decision, Node, ScryModel } from "../../entities/model/viewmodel";
import { useToast, type ToastFn } from "../../shared/feedback/Toast";
import { PageSection, SectionEditor, EYEBROW } from "../../shared/ui/pagekit";

/** A node's decision records: its own, then each ancestor's, nearest first. */
export function nodeDecisions(
  model: ScryModel,
  node: Node,
): { own: Decision[]; inherited: { decision: Decision; from: Node }[] } {
  const all = model.decisions ?? [];
  const byId = new Map(model.nodes.map((n) => [n.id, n] as const));
  // A record reaches down only into the nodes holding code it covers; one
  // that covers no file (a project-wide rule) reaches every node below it.
  const holds = (id: string) => {
    for (let n = byId.get(id); n; n = n.parentId ? byId.get(n.parentId) : undefined) if (n.id === node.id) return true;
    return false;
  };
  const reaches = (d: Decision) => d.applies.length === 0 || (d.covers ?? []).some(holds);
  const inherited: { decision: Decision; from: Node }[] = [];
  for (let p = node.parentId ? byId.get(node.parentId) : undefined; p; p = p.parentId ? byId.get(p.parentId) : undefined)
    for (const d of all) if (d.nodeId === p.id && reaches(d)) inherited.push({ decision: d, from: p });
  return { own: all.filter((d) => d.nodeId === node.id), inherited };
}

/** Whether a glob of `d`'s matches no product file. */
export function matchesNothing(d: Decision, glob: string): boolean {
  return d.unmatched?.includes(glob) ?? false;
}

/** Delete `d` at once and offer Undo, which writes the same record back. */
export function removeDecision(editor: Editor, d: Decision, toast: ToastFn) {
  editor.deleteDecision(d.id);
  const { title, applies, context, decision, consequences } = d;
  toast(`Deleted “${title}”`, "info", {
    label: "Undo",
    run: () => editor.saveDecision(d.id, { title, applies, context, decision, consequences }),
  });
}

/** Inline `code` spans, the rest plain. A Rust intra-doc link's brackets
 *  (``[`name`]``) are dropped: the name is the reference. */
function inline(text: string): ReactNode[] {
  return text
    .replace(/\[(`[^`]+`)\]/g, "$1")
    .split(/(`[^`]+`)/)
    .map((part, i) =>
    part.startsWith("`") && part.endsWith("`") && part.length > 1 ? (
      <code key={i} className="rounded bg-[var(--surface-hover)] px-1 font-mono text-[0.9em]">
        {part.slice(1, -1)}
      </code>
    ) : (
      part
    ),
  );
}

/** Markdown as decisions are written: paragraphs and `-` lists, inline code. */
export function DecisionText({ text }: { text: string }) {
  const blocks = text.split(/\n\s*\n/).filter((b) => b.trim() !== "");
  return (
    <div className="flex flex-col gap-2 text-sm leading-relaxed text-[var(--text-secondary)]">
      {blocks.map((block, i) => {
        const lines = block.split("\n");
        const items = lines.every((l) => /^\s*[-*]\s+/.test(l) || /^\s{2,}\S/.test(l));
        if (items) {
          const merged = lines.reduce<string[]>((acc, l) => {
            if (/^\s*[-*]\s+/.test(l)) acc.push(l.replace(/^\s*[-*]\s+/, ""));
            else acc[acc.length - 1] += ` ${l.trim()}`;
            return acc;
          }, []);
          return (
            <ul key={i} className="ml-4 list-disc">
              {merged.map((item, j) => (
                <li key={j}>{inline(item)}</li>
              ))}
            </ul>
          );
        }
        return <p key={i}>{inline(lines.map((l) => l.trim()).join(" "))}</p>;
      })}
    </div>
  );
}

const FIELD =
  "w-full resize-y rounded border border-[var(--border)] bg-[var(--surface-field)] px-2 py-1.5 text-sm leading-relaxed text-[var(--text)] focus:border-[var(--accent)] focus:outline-none";
const ICON_BTN =
  "rounded p-0.5 text-[var(--text-ghost)] transition-colors hover:bg-[var(--surface-hover)] group-hover/dec:text-[var(--text-tertiary)]";

const PARTS = [
  { key: "context", label: "Context", placeholder: "What went wrong, or what was weighed" },
  { key: "decision", label: "Decision", placeholder: "What was chosen, and what was rejected" },
  { key: "consequences", label: "Consequences", placeholder: "What it costs, what must stay true" },
] as const;

/** The form for one record: title, what it applies to, its three parts. */
function DecisionForm({
  initial,
  onCommit,
  onClose,
}: {
  initial: DecisionDraft;
  onCommit: (draft: DecisionDraft) => void;
  onClose: () => void;
}) {
  return (
    <SectionEditor<DecisionDraft> initial={initial} onCommit={onCommit} onClose={onClose}>
      {(draft, setDraft) => (
        <div className="flex flex-col gap-2">
          <input
            autoFocus
            value={draft.title}
            onChange={(e) => setDraft({ ...draft, title: e.target.value })}
            placeholder="The decision, in a few words"
            className={FIELD}
          />
          <label className="flex flex-col gap-1">
            <span className={EYEBROW}>Applies to</span>
            <textarea
              value={draft.applies.join("\n")}
              onChange={(e) => setDraft({ ...draft, applies: e.target.value.split("\n") })}
              rows={Math.max(1, draft.applies.length)}
              placeholder="src/water/**  (one file glob per line; none for the whole system)"
              className={`${FIELD} font-mono text-xs`}
            />
          </label>
          {PARTS.map((p) => (
            <label key={p.key} className="flex flex-col gap-1">
              <span className={EYEBROW}>{p.label}</span>
              <textarea
                value={draft[p.key]}
                onChange={(e) => setDraft({ ...draft, [p.key]: e.target.value })}
                rows={Math.max(2, draft[p.key].split("\n").length + 1)}
                placeholder={p.placeholder}
                className={FIELD}
              />
            </label>
          ))}
        </div>
      )}
    </SectionEditor>
  );
}

/** What the form commits: blank glob lines dropped, text trimmed. */
function tidy(d: DecisionDraft): DecisionDraft {
  return {
    title: d.title.trim(),
    applies: d.applies.map((g) => g.trim()).filter(Boolean),
    context: d.context.trim(),
    decision: d.decision.trim(),
    consequences: d.consequences.trim(),
  };
}

/** One record: its title as the row, opening to its parts and globs. */
function DecisionRow({
  d,
  from,
  editor,
  onSelectNode,
}: {
  d: Decision;
  /** The node it is inherited from; absent for the node's own. */
  from?: Node;
  editor: Editor | undefined;
  onSelectNode: (id: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const { toast } = useToast();
  const stale = (d.unmatched?.length ?? 0) > 0;
  if (editing && editor)
    return (
      <li className="rounded-md bg-[var(--surface-inset)] p-2">
        <DecisionForm
          initial={{ title: d.title, applies: d.applies, context: d.context, decision: d.decision, consequences: d.consequences }}
          onCommit={(draft) => editor.saveDecision(d.id, tidy(draft))}
          onClose={() => setEditing(false)}
        />
      </li>
    );
  return (
    <li className="group/dec" data-decision={d.id}>
      <div className="flex min-w-0 items-baseline gap-1.5">
        <button
          type="button"
          onClick={() => setOpen(!open)}
          aria-expanded={open}
          className="flex min-w-0 flex-1 items-baseline gap-1.5 text-left"
          title={d.file}
        >
          <ChevronRight
            className={`h-3 w-3 shrink-0 translate-y-0.5 text-[var(--text-ghost)] transition-transform ${open ? "rotate-90" : ""}`}
          />
          <span className={`min-w-0 text-sm ${from ? "text-[var(--text-secondary)]" : "text-[var(--text)]"}`}>{d.title}</span>
          {stale && (
            <span
              className="shrink-0 font-mono text-2xs text-amber-600 dark:text-amber-400"
              title={`Matches no file: ${d.unmatched!.join(", ")}`}
            >
              stale
            </span>
          )}
          {!stale && d.outdated && (
            <span
              className="shrink-0 font-mono text-2xs text-amber-600 dark:text-amber-400"
              title="Its code changed since it was last written or confirmed: it may no longer hold"
            >
              outdated
            </span>
          )}
        </button>
        {from && (
          <button
            type="button"
            onClick={() => onSelectNode(from.id)}
            className="shrink-0 text-xs text-[var(--text-muted)] hover:text-[var(--text)] hover:underline"
          >
            from {from.name}
          </button>
        )}
        {editor && (
          <span className="flex shrink-0 items-center gap-0.5">
            <button type="button" aria-label="edit" title="Edit this decision" onClick={() => setEditing(true)} className={`${ICON_BTN} hover:text-[var(--text)]`}>
              <Pencil className="h-3.5 w-3.5" />
            </button>
            <button
              type="button"
              aria-label="delete"
              title="Delete this decision (Undo in the toast)"
              onClick={() => removeDecision(editor, d, toast)}
              className={`${ICON_BTN} hover:text-red-600 dark:hover:text-red-400`}
            >
              <Trash2 className="h-3.5 w-3.5" />
            </button>
          </span>
        )}
      </div>
      {open && (
        <div className="mb-2 mt-1.5 flex flex-col gap-2 pl-[18px]">
          {PARTS.filter((p) => d[p.key].trim()).map((p) => (
            <div key={p.key} className="flex flex-col gap-0.5">
              <span className={EYEBROW}>{p.label}</span>
              <DecisionText text={d[p.key]} />
            </div>
          ))}
          <div className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5 font-mono text-xs text-[var(--text-tertiary)]">
            <span className={EYEBROW}>Applies to</span>
            {d.applies.length === 0 ? (
              <span>the whole system</span>
            ) : (
              d.applies.map((g) =>
                matchesNothing(d, g) ? (
                  <span key={g} className="text-amber-600 line-through decoration-amber-500/50 dark:text-amber-400" title="Matches no file">
                    {g}
                  </span>
                ) : (
                  <span key={g}>{g}</span>
                ),
              )
            )}
          </div>
        </div>
      )}
    </li>
  );
}

export function DecisionsSection({
  node,
  model,
  editor,
  onSelectNode,
}: {
  node: Node;
  model: ScryModel;
  editor: Editor | undefined;
  onSelectNode: (id: string) => void;
}) {
  const [adding, setAdding] = useState(false);
  const { own, inherited } = nodeDecisions(model, node);
  if (own.length === 0 && inherited.length === 0 && !editor) return null;
  const boundary =
    node.kind === "system" ? [] : (model.boundaries?.[node.id] ?? []).map((b) => b.pattern);
  return (
    <PageSection
      title="Decisions"
      count={own.length + inherited.length}
      hint="Decision records: what went wrong or was weighed, what was chosen, what it costs. Each is a file under docs/decisions/; a node inherits the ones above it."
      right={
        editor &&
        !adding && (
          <button
            type="button"
            onClick={() => setAdding(true)}
            className="invisible flex items-center gap-1 text-xs text-[var(--text-tertiary)] hover:text-[var(--text)] group-hover/sec:visible"
          >
            <Plus className="h-3 w-3" />
            Add
          </button>
        )
      }
    >
      {adding && editor && (
        <div className="mb-2 rounded-md bg-[var(--surface-inset)] p-2">
          <DecisionForm
            initial={{ title: "", applies: boundary, context: "", decision: "", consequences: "" }}
            onCommit={(draft) => {
              const d = tidy(draft);
              if (d.title) editor.saveDecision(null, d);
            }}
            onClose={() => setAdding(false)}
          />
        </div>
      )}
      {own.length === 0 && inherited.length === 0 ? (
        !adding && <p className="text-sm italic text-[var(--text-muted)]">None recorded.</p>
      ) : (
        <ul className="flex flex-col gap-1">
          {own.map((d) => (
            <DecisionRow key={d.id} d={d} editor={editor} onSelectNode={onSelectNode} />
          ))}
          {inherited.map(({ decision, from }) => (
            <DecisionRow key={decision.id} d={decision} from={from} editor={editor} onSelectNode={onSelectNode} />
          ))}
        </ul>
      )}
    </PageSection>
  );
}
