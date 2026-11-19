import { describe, expect, it, vi } from "vitest";

const invoke = vi.fn((_cmd: string, _args?: Record<string, unknown>) => Promise.resolve());
vi.mock("@tauri-apps/api/core", () => ({ invoke: (cmd: string, args?: Record<string, unknown>) => invoke(cmd, args) }));

import { makeDerivedEditor } from "./derivedEditor";
import type { Node, ScryModel } from "../../entities/model/viewmodel";

const node = (id: string, kind: Node["kind"]): Node => ({ id, kind, name: id }) as Node;

describe("derivedEditor", () => {
  it("When any node above code level is renamed, writes its readable name to structure.toml", () => {
    const model = {
      nodes: [node("sys", "system"), node("dev", "person"), node("app", "container"), node("ui", "component"), node("f", "symbol")],
    } as ScryModel;
    const onError = vi.fn();
    const editor = makeDerivedEditor({ projectPath: "/p", model, onWrite: () => {}, onError });
    for (const id of ["sys", "dev", "app", "ui", "f"]) editor.updateNode(id, { name: `${id} renamed` });
    const renamed = invoke.mock.calls.filter(([cmd]) => cmd === "rename_node").map(([, args]) => args?.nodeId);
    expect(renamed).toEqual(["sys", "dev", "app", "ui"]);
    expect(onError).toHaveBeenCalledOnce();
  });
});

describe("derivedEditor decisions", () => {
  it("When a decision record is saved or deleted, writes or removes its file and shows the change until it is re-read", () => {
    invoke.mockClear();
    const rec = { id: "0001-grid", file: "docs/decisions/0001-grid.md", title: "Grid", applies: [], context: "", decision: "A grid.", consequences: "", nodeId: "sys" };
    const model = { nodes: [node("sys", "system")], decisions: [rec] } as unknown as ScryModel;
    const onWrite = vi.fn<(write: Promise<unknown>, apply: (m: ScryModel) => ScryModel) => void>();
    const editor = makeDerivedEditor({ projectPath: "/p", model, onWrite, onError: () => {} });
    const draft = { title: "Grid, not force", applies: [], context: "", decision: "A grid.", consequences: "" };
    editor.saveDecision("0001-grid", draft);
    editor.saveDecision(null, { ...draft, title: "New" });
    editor.deleteDecision("0001-grid");
    expect(invoke.mock.calls.map(([cmd, a]) => [cmd, a?.id])).toEqual([
      ["save_decision", "0001-grid"],
      ["save_decision", null],
      ["delete_decision", "0001-grid"],
    ]);
    const [saved, , deleted] = onWrite.mock.calls.map(([, apply]) => apply(model));
    expect(saved!.decisions![0]!.title).toBe("Grid, not force");
    expect(deleted!.decisions).toEqual([]);
  });
});

describe("derivedEditor pending edits", () => {
  it("When a node is renamed, shows the new name until the write is re-read", () => {
    const model = { nodes: [node("sys", "system")] } as ScryModel;
    const onWrite = vi.fn<(write: Promise<unknown>, apply: (m: ScryModel) => ScryModel) => void>();
    const editor = makeDerivedEditor({ projectPath: "/p", model, onWrite, onError: () => {} });
    editor.updateNode("sys", { name: "Scryer" });
    expect(onWrite).toHaveBeenCalledOnce();
    const apply = onWrite.mock.calls[0]![1];
    expect(apply(model).nodes[0]!.name).toBe("Scryer");
  });
});
