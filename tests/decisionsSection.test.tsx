/** Claims for the Decisions section: a node's decision records, its own then
 *  inherited, and deleting one with Undo. */
import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { DecisionsSection, matchesNothing, nodeDecisions, removeDecision } from "../src/widgets/node-page-sections/DecisionsSection";
import type { Decision, Node, ScryModel } from "../src/entities/model/viewmodel";
import type { Editor } from "../src/entities/model/editor";

const n = (id: string, parentId?: string): Node => ({ id, kind: "component", name: id.toUpperCase(), parentId }) as Node;
const rec = (id: string, nodeId: string, over: Partial<Decision> = {}): Decision => ({
  id,
  file: `docs/decisions/${id}.md`,
  title: `Title ${id}`,
  applies: [],
  context: "",
  decision: "",
  consequences: "",
  nodeId,
  ...over,
});

describe("DecisionsSection", () => {
  it("Lists a node's own decision records, then those it inherits from the nodes above it, nearest first", () => {
    const model = {
      nodes: [n("sys"), n("app", "sys"), n("ui", "app"), n("tree", "ui")],
      links: [],
      decisions: [rec("0001-store", "sys"), rec("0002-grid", "ui"), rec("0003-rows", "tree"), rec("0004-other", "app")],
    } as unknown as ScryModel;
    const { own, inherited } = nodeDecisions(model, model.nodes[3]!);
    expect(own.map((d) => d.id)).toEqual(["0003-rows"]);
    expect(inherited.map(({ decision, from }) => [decision.id, from.id])).toEqual([
      ["0002-grid", "ui"],
      ["0004-other", "app"],
      ["0001-store", "sys"],
    ]);
    const html = renderToStaticMarkup(<DecisionsSection node={model.nodes[3]!} model={model} editor={undefined} onSelectNode={() => {}} />);
    expect(html.indexOf("Title 0003-rows")).toBeLessThan(html.indexOf("Title 0002-grid"));
    expect(html).toContain("from UI");
  });

  it("Inherits a record from above only when it covers code inside the node, or covers no file at all", () => {
    const model = {
      nodes: [n("sys"), n("core", "sys"), n("bubbles", "core"), n("game", "sys"), n("swim", "game")],
      links: [],
      decisions: [
        rec("0001-bubbles", "sys", { applies: ["src/Core/Bubbles.cs", "src/Game/View.cs"], covers: ["bubbles", "game"] }),
        rec("0002-everywhere", "sys"),
      ],
    } as unknown as ScryModel;
    const ids = (id: string) => nodeDecisions(model, model.nodes.find((x) => x.id === id)!).inherited.map(({ decision }) => decision.id);
    expect(ids("bubbles")).toEqual(["0001-bubbles", "0002-everywhere"]);
    expect(ids("swim"), "game's own file is covered, not swim's").toEqual(["0002-everywhere"]);
  });

  it("If a decision applies to a glob that matches no file, then marks it stale", () => {
    const d = rec("0001-old", "sys", { applies: ["src/gone/**", "src/here.ts"], unmatched: ["src/gone/**"] });
    expect(matchesNothing(d, "src/gone/**")).toBe(true);
    expect(matchesNothing(d, "src/here.ts")).toBe(false);
    const model = { nodes: [{ ...n("sys"), kind: "system" }], links: [], decisions: [d] } as unknown as ScryModel;
    const html = renderToStaticMarkup(<DecisionsSection node={model.nodes[0]!} model={model} editor={undefined} onSelectNode={() => {}} />);
    expect(html).toContain("stale");
  });

  it("When a decision's code has changed since it was checked, marks it outdated", () => {
    const d = rec("0033-lit", "sys", { applies: ["src/Sweeper.cs"], outdated: true });
    const model = { nodes: [{ ...n("sys"), kind: "system" }], links: [], decisions: [d] } as unknown as ScryModel;
    const html = renderToStaticMarkup(<DecisionsSection node={model.nodes[0]!} model={model} editor={undefined} onSelectNode={() => {}} />);
    expect(html).toContain("outdated");
    const current = { ...model, decisions: [{ ...d, outdated: false }] } as unknown as ScryModel;
    expect(renderToStaticMarkup(<DecisionsSection node={model.nodes[0]!} model={current} editor={undefined} onSelectNode={() => {}} />)).not.toContain("outdated");
  });

  it("When a decision is deleted, removes it at once and offers Undo, which writes the same record back", () => {
    const editor: Editor = { updateNode: vi.fn(), saveDecision: vi.fn(), deleteDecision: vi.fn() };
    const toast = vi.fn();
    const d = rec("0007-swimmer", "fish", { title: "Not solid", applies: ["src/Swimmer.cs"], decision: "Trade momentum." });
    removeDecision(editor, d, toast);
    expect(editor.deleteDecision).toHaveBeenCalledWith("0007-swimmer");
    expect(editor.saveDecision).not.toHaveBeenCalled();
    const action = toast.mock.calls[0]![2] as { label: string; run: () => void };
    expect(action.label).toBe("Undo");
    action.run();
    expect(editor.saveDecision).toHaveBeenCalledWith("0007-swimmer", {
      title: "Not solid",
      applies: ["src/Swimmer.cs"],
      context: "",
      decision: "Trade momentum.",
      consequences: "",
    });
  });
});
