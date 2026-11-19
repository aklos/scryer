/**
 * Editor callbacks — the contract between the node pages and whatever applies
 * edits. App wires in the derived editor (`features/derived-tree`), which
 * writes each edit where the code keeps it: a node's name and description, a
 * claim's wording, a new claim as a todo stub, a decision record's file.
 */

import type { Claim, Decision } from "./viewmodel";

/** What a person writes of a decision record; its home node is derived. */
export type DecisionDraft = Pick<Decision, "title" | "applies" | "context" | "decision" | "consequences">;

export interface Editor {
  updateNode: (
    nodeId: string,
    patch: {
      name?: string;
      description?: string;
      claims?: Claim[];
    },
  ) => void;
  /** Write a decision record: `id` null makes a new numbered file from the
   *  title; an id writes that file, making it again if it was deleted. */
  saveDecision: (id: string | null, draft: DecisionDraft) => void;
  /** Delete a decision record's file. */
  deleteDecision: (id: string) => void;
}
