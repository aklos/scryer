/**
 * The powerline status bar — chevron-tiled segments along the window's bottom
 * edge. Left side reads the tree's standing at a glance: the subagent launch
 * setup, the claims by derived status, dark files, and the tree's size. Right
 * side carries the agent's live activity with Cancel while a fixture fill
 * runs, and the agent session you follow: its latest step streams through the
 * middle, with Stop, or Resume while the follow is paused.
 *
 * Segment shades come from the theme surface vars via an inline `--sb`, which the
 * CSS reuses for each chevron's triangle so the tiling stays seamless (see the
 * `.pl` block in index.css).
 */

import type { CSSProperties } from "react";
import { Eye, EyeOff, Loader2, Play, X } from "lucide-react";
import { AgentMark } from "../../shared/ui/pagekit";
import type { AgentSession } from "../../features/agent-launch/useAgentSession";
import { darkBoundaries, type ModelHealthReport } from "../../entities/model/health";
import { AGENT_LABEL, type ResolvedLaunch } from "../../features/agent-launch/launchSettings";
import { Term } from "../../entities/model/Term";
import type { ScryModel } from "../../entities/model/viewmodel";
import type { SpecialPage } from "../../entities/model/navigation";

interface PowerlineProps {
  model: ScryModel;
  agent: AgentSession;
  /** Claims mapped, dark files, claim states; null until the first fetch. */
  health: ModelHealthReport | null;
  /** The subagent launch setup a fixture fill will run with. */
  launch: ResolvedLaunch;
  onOpenSpecial: (page: SpecialPage) => void;
  onOpenSettings: () => void;
  /** The agent session the wiki and map follow, when one is. */
  follow?: FollowBar;
}

export interface FollowBar {
  title: string;
  /** Its latest step, as one line. */
  now?: string;
  /** Paused: you went elsewhere, or accepted an agent's show. */
  paused: boolean;
  /** Between turns: followed still, waiting for its next one. */
  idle?: boolean;
  onResume: () => void;
  onStop: () => void;
}

/** Inline `--sb` carrier — drives both a segment's fill and its chevron edge. */
const sb = (value: string): CSSProperties => ({ ["--sb" as string]: value }) as CSSProperties;

export function Powerline({ model, agent, health, launch, onOpenSpecial, onOpenSettings, follow }: PowerlineProps) {
  // Code no test reaches by import.
  const dark = darkBoundaries(health).total;
  const counts = health?.derivedStatus.totals;

  const busy = agent.running;
  const agentLabel = agent.label;
  const agentActivity = agent.activity;

  return (
    <div className={`pl ${busy ? "working" : ""}`}>
      {/* Agent launch — which subagent a fill will run with (model + effort);
          click to open the settings panel. */}
      <button
        type="button"
        onClick={onOpenSettings}
        className="seg"
        style={sb("color-mix(in srgb, var(--text) 9%, var(--surface-canvas))")}
        title="Subagent launch setup — which agent fills the model, and its model + reasoning effort. Click to change."
      >
        <AgentMark />
        {launch.agent ? (
          <>
            <span className="font-medium text-[var(--text-secondary)]">
              {AGENT_LABEL[launch.agent]}
            </span>
            <span className="pl-md text-[var(--text-tertiary)]">{launch.model || "default"}</span>
            <span className="pl-md text-[var(--text-ghost)]">·</span>
            <span className="pl-md text-[var(--text-tertiary)]">{launch.effort}</span>
          </>
        ) : (
          <span className="text-[var(--text-tertiary)]">no agent</span>
        )}
      </button>

      {/* Claims by derived status. Click for the agent sessions moving
          them. */}
      <button
        type="button"
        onClick={() => onOpenSpecial("session")}
        className="seg"
        style={sb("color-mix(in srgb, var(--text) 4%, var(--surface-canvas))")}
      >
        {counts ? (
          <>
            <span className="pl-strong font-medium">{counts.proven}</span>
            <Term id="proven" above className="text-[var(--text-secondary)]" />
            <span className="text-[var(--text-tertiary)]">
              {counts.unproven > 0 && (
                <>
                  · {counts.unproven} <Term id="unproven" above />{" "}
                </>
              )}
              · {counts.stale} <Term id="outdated" above /> · {counts.failing} <Term id="failing" above /> ·{" "}
              {counts.planned} <Term id="todo" above />
            </span>
          </>
        ) : (
          <span className="text-[var(--text-secondary)]">claims —</span>
        )}
      </button>

      {/* Dark code — files under a node's boundary that no claim reads into (the
          code→model direction). Click to list them on the special page. */}
      <button
        type="button"
        onClick={() => onOpenSpecial("dark")}
        className="seg pl-sm"
        style={sb("color-mix(in srgb, var(--text) 4%, var(--surface-canvas))")}
      >
        {health == null ? (
          <span className="text-[var(--text-secondary)]">dark code —</span>
        ) : dark > 0 ? (
          <>
            <span className="pl-strong font-medium">{dark}</span>
            <Term id="dark" above className="text-[var(--text-secondary)]">
              dark file{dark === 1 ? "" : "s"}
            </Term>
          </>
        ) : (
          <span className="text-[var(--text-secondary)]">no dark code</span>
        )}
      </button>

      {/* Model size. */}
      <div className="seg pl-lg" style={sb("color-mix(in srgb, var(--text) 2.5%, var(--surface-canvas))")}>
        <span className="text-[var(--text-tertiary)]">
          {model.nodes.length} node{model.nodes.length === 1 ? "" : "s"}
        </span>
      </div>

      {/* Center: the live transient stream (tool calls, prose, status) while the
          agent works — plain, unstyled text so it stays clearly distinct from
          the violet "what it's doing" label on the right. Doubles as the flex
          spacer that pushes the right segments to the window edge when idle. */}
      <div className="pl-msg">
        {busy && agentActivity ? (
          <span className="max-w-full truncate text-[var(--text-tertiary)]" title={agentActivity}>
            {agentActivity}
          </span>
        ) : (
          follow?.now &&
          !follow.paused && (
            <span key={follow.now} className="pl-step max-w-full truncate text-[var(--text-tertiary)]" title={follow.now}>
              {follow.now}
            </span>
          )
        )}
      </div>

      {follow && <FollowSegments follow={follow} />}

      {busy ? (
        <>
          <div
            className="rseg r-agent min-w-0"
            style={sb("color-mix(in srgb, var(--color-violet-500) 14%, var(--surface-active))")}
            title={agentLabel ?? undefined}
          >
            <Loader2 className="h-3 w-3 shrink-0 animate-spin" />
            <span className="shrink-0">{agentLabel}</span>
          </div>
          <button
            type="button"
            onClick={agent.cancel}
            className="rseg"
            style={sb("color-mix(in srgb, var(--text) 9%, var(--surface-canvas))")}
          >
            <X className="h-3 w-3" />
            cancel
          </button>
        </>
      ) : null}
    </div>
  );
}

/** The followed session on the bar's right, as one segment: an icon for its state (a pulsing eye while it works,
 *  a still one between turns, struck out while paused: always an eye, so it never reads as a button), its name, then Resume while paused and Stop as icon buttons.
 *  Its name gives way first when the bar is tight, never the buttons. */
export function FollowSegments({ follow }: { follow: FollowBar }) {
  return (
    <div
      className="rseg pl-follow min-w-0"
      style={sb("color-mix(in srgb, var(--color-violet-500) 14%, var(--surface-active))")}
    >
      <span
        className="flex min-w-0 items-center gap-1.5"
        title={
          follow.paused
            ? `Paused following ${follow.title}: resume to go back to where it works`
            : follow.idle
              ? `Following ${follow.title}: idle between turns, the view moves again when it works`
              : `Following ${follow.title}: the wiki and map go where it works`
        }
      >
        {follow.paused ? (
          <EyeOff aria-label="paused" className="h-3 w-3 shrink-0 text-violet-600 opacity-60 dark:text-violet-400" />
        ) : (
          <Eye
            aria-label={follow.idle ? "idle" : "working"}
            className={`h-3 w-3 shrink-0 text-violet-600 dark:text-violet-400 ${follow.idle ? "opacity-60" : "animate-pulse"}`}
          />
        )}
        <span
          className={`min-w-0 max-w-[24ch] truncate ${follow.paused || follow.idle ? "text-[var(--text-secondary)]" : "text-[var(--text)]"}`}
        >
          {follow.title}
        </span>
      </span>
      {follow.paused && (
        <button
          type="button"
          onClick={follow.onResume}
          className="pl-ibtn"
          aria-label="resume"
          title="Resume: go back to where the session works, and follow it again"
        >
          <Play className="h-2.5 w-2.5" fill="currentColor" />
        </button>
      )}
      <button type="button" onClick={follow.onStop} className="pl-ibtn" aria-label="stop" title="Stop following">
        <X className="h-3 w-3" strokeWidth={2.5} />
      </button>
    </div>
  );
}
