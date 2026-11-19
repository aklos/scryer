//! The C4 tree, derived. Containers are the packages the manifests declare,
//! components the modules or directories inside them, symbols the extracted
//! definitions, links the import graph between them. Claims are the lifted
//! test descriptions, placed by test level: e2e under the system, integration
//! under its container, unit under its component; a symbol records the claims
//! whose tests name it. Nothing here is authored except the little
//! `structure.toml` adds: the persons and externals, and the relationships
//! declared between them, the system and its containers.

use crate::claim_text::FileLift;
use crate::code_map::{ContainerFacts, Edge, ExternalImport, FileContext};
use crate::code_map::Member;
use crate::structure::{ClaimLevel, Structure};
use scryer_core::derived_tree::{DerivedClaim, DerivedTree};
use scryer_core::style::{Isolation, Styles};
use scryer_core::{
    Kind, Link, LinkKind, Node, Claim, SchemaProperty, ScryModel, Source, SourceLocation,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Everything the tree is derived from.
pub struct DeriveInput<'a> {
    pub project_name: &'a str,
    pub containers: &'a [ContainerFacts],
    /// Parsed product files with their symbols.
    pub files: &'a [FileContext],
    pub file_edges: &'a [Edge],
    /// Imports of packages outside the repository, for the IPC a frontend
    /// talks to its host through (`@tauri-apps/api`).
    pub external_imports: &'a [ExternalImport],
    /// Every product source file's lifted claims and module doc.
    pub lifts: &'a BTreeMap<String, FileLift>,
    /// Every file in the project, for manifest conventions.
    pub all_files: &'a BTreeSet<String>,
    pub structure: &'a Structure,
    /// The style table: the built-ins plus the project's own styles, which
    /// name the layers a styled container's components can take.
    pub styles: &'a Styles,
    /// Each container's manifest description by directory, with the
    /// manifest it came from, for a container no entry module doc describes.
    pub manifest_descriptions: &'a BTreeMap<String, (String, String)>,
    /// The project's root `ARCHITECTURE.md`: the system's description.
    pub architecture: Option<&'a str>,
    /// The decision records under `docs/decisions/`, file → text.
    pub decisions: &'a BTreeMap<String, String>,
    /// Every product source file's content print (`decisions::file_print`),
    /// to tell which decisions their code has moved on from.
    pub file_prints: &'a BTreeMap<String, String>,
    pub fingerprint: u64,
}

/// Where a description in `structure.toml` is written and read.
pub const STRUCTURE_FILE: &str = ".scryer/structure.toml";
/// Where the system's description and decisions are written and read.
pub const ARCHITECTURE_FILE: &str = "ARCHITECTURE.md";

/// A markdown file's first paragraph and the rest after it, a title
/// heading above the first paragraph skipped.
pub fn markdown_parts(text: &str) -> (Option<String>, Option<String>) {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines
        .iter()
        .position(|l| !l.trim().is_empty() && !l.trim_start().starts_with("# "))
        .unwrap_or(lines.len());
    let end = lines[start..].iter().position(|l| l.trim().is_empty()).map_or(lines.len(), |n| start + n);
    let summary = lines[start..end].join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
    let body = lines[end..].join("\n").trim().to_string();
    ((!summary.is_empty()).then_some(summary), (!body.is_empty()).then_some(body))
}

/// The technology a React function component's symbol carries: its
/// properties are its props, and it is no data shape. Mirrors
/// `REACT_COMPONENT` in the frontend's `viewmodel.ts`.
pub const REACT_COMPONENT: &str = "React component";

const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

/// A deterministic id in the model's `<prefix>-<suffix>` shape, so the same
/// code always derives the same ids.
fn stable_id(prefix: &str, key: &str, taken: &mut HashSet<String>) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in key.bytes() {
        hash = (hash ^ b as u64).wrapping_mul(0x100000001b3);
    }
    loop {
        let suffix: String = (0..8)
            .map(|i| ALPHABET[((hash >> (i * 5)) & 31) as usize] as char)
            .collect();
        let id = format!("{prefix}-{suffix}");
        if taken.insert(id.clone()) {
            return id;
        }
        hash = hash.wrapping_mul(0x100000001b3).wrapping_add(1);
    }
}

/// Test code by path: test directories and the runners' file conventions.
pub fn is_test_path(rel: &str) -> bool {
    let (dirs, file) = rel.rsplit_once('/').unwrap_or(("", rel));
    if dirs
        .split('/')
        .any(|d| matches!(d, "tests" | "test" | "__tests__" | "spec" | "e2e"))
    {
        return true;
    }
    let stem = file.split('.').next().unwrap_or(file);
    file.contains(".test.")
        || file.contains(".spec.")
        || file == "conftest.py"
        || (file.ends_with(".py") && (stem.starts_with("test_") || stem.ends_with("_test")))
        || file.ends_with("_test.go")
        || (file.ends_with(".rb") && (stem.ends_with("_spec") || stem.ends_with("_test") || stem.starts_with("test_")))
        || ([".cs", ".java", ".kt", ".php"].iter().any(|e| file.ends_with(e))
            && (stem.ends_with("Tests") || stem.ends_with("Test")))
}

/// A test file's stem with its runner markers dropped: `tree.test.ts`,
/// `test_tree.py`, `tree_spec.rb` and `TreeTests.cs` all name `tree`/`Tree`.
fn tested_stem(file: &str) -> String {
    let stem = file.split('.').next().unwrap_or(file);
    let stem = stem.strip_prefix("test_").unwrap_or(stem);
    let stem = stem.strip_suffix("_test").or_else(|| stem.strip_suffix("_spec")).unwrap_or(stem);
    let stem = stem.strip_suffix("Tests").or_else(|| stem.strip_suffix("Test")).unwrap_or(stem);
    stem.to_string()
}

fn file_name(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

fn file_stem(rel: &str) -> &str {
    let name = file_name(rel);
    name.split('.').next().unwrap_or(name)
}

const ENTRY_FILES: &[&str] = &[
    "lib.rs", "main.rs", "mod.rs", "index.ts", "index.tsx", "index.js", "index.jsx", "index.mjs",
    "__init__.py", "main.py", "Program.cs", "doc.go", "package-info.java",
];

/// The file that speaks for its folder: an entry file, or in a language
/// without one, the file named after the folder (`Cargo/Cargo.cs`).
fn is_folder_root(rel: &str) -> bool {
    let parent = rel.rsplit_once('/').map(|(d, _)| d.rsplit('/').next().unwrap_or(d));
    ENTRY_FILES.contains(&file_name(rel)) || parent.is_some_and(|p| p == file_stem(rel))
}

fn is_test_container(c: &ContainerFacts) -> bool {
    let base = c.dir.rsplit('/').next().unwrap_or(&c.dir).to_lowercase();
    let name = c.name.to_lowercase();
    [base, name].iter().any(|n| {
        n.ends_with(".tests") || n.ends_with("-tests") || n.ends_with("_tests") || n.ends_with(".test")
            || n == "tests"
    })
}

/// Where a file sits inside its container: `crates/x/src/lib.rs` in
/// `crates/x` is `src/lib.rs`.
fn inner_of<'p>(container_dir: &str, rel: &'p str) -> &'p str {
    if container_dir.is_empty() {
        rel
    } else {
        rel.strip_prefix(container_dir).and_then(|r| r.strip_prefix('/')).unwrap_or(rel)
    }
}

/// Where a file sits inside its container, the source root stripped:
/// `crates/x/src/domain/model.rs` reads (`crates/x/src`, `domain/model.rs`).
fn inner_path<'p>(container_dir: &str, rel: &'p str) -> (&'p str, &'p str) {
    let inner = if container_dir.is_empty() {
        rel
    } else {
        rel.strip_prefix(container_dir).and_then(|r| r.strip_prefix('/')).unwrap_or(rel)
    };
    // `src/` is a source root; so is `lib/` for Ruby, where a gem keeps its code.
    let inner = inner
        .strip_prefix("src/")
        .or_else(|| inner.strip_prefix("lib/").filter(|_| rel.ends_with(".rb")))
        .unwrap_or(inner);
    (rel[..rel.len() - inner.len()].trim_end_matches('/'), inner)
}

/// A tool's configuration file outside its container's source root
/// (`vite.config.ts`, `docs/astro.config.mjs`, `harness/vite.config.ts`): it
/// configures the build and is no part of the product. One inside `src/`
/// (Astro's `content.config.ts`) is product code like any other.
fn is_tool_config(container_dir: &str, rel: &str) -> bool {
    !inner_path(container_dir, rel).0.ends_with("src") && file_name(rel).contains(".config.")
}

/// A member as the property a symbol node shows: an optional one keeps its
/// `?` on the label.
fn property(m: &Member) -> SchemaProperty {
    SchemaProperty {
        label: if m.optional { format!("{}?", m.name) } else { m.name.clone() },
        description: m.doc.clone().unwrap_or_default(),
        ty: m.ty.clone(),
    }
}

/// The component a product file belongs to: the first directory under the
/// source root, or the file's own module when it sits at the root. A first
/// directory named for one of the container's `layers` is a layer, not a
/// component: each directory inside it is a component, and so is each file
/// loose in it, named for its job — never for the layer. (The folder's own
/// root file is the container's wiring: `layer_root`.)
/// Returns (component path, display name, whether the component is one file).
fn component_of(container_dir: &str, rel: &str, layers: &[String], split: bool) -> (String, String, bool) {
    let (root, inner) = inner_path(container_dir, rel);
    let join = |seg: &str| if root.is_empty() { seg.to_string() } else { format!("{root}/{seg}") };
    match inner.split_once('/') {
        Some((layer, rest)) if layers.iter().any(|l| l == layer) => match rest.split_once('/') {
            Some((dir, _)) => (join(&format!("{layer}/{dir}")), dir.to_string(), false),
            // A style that isolates its slices (feature-sliced) reads the files
            // loose in a layer folder as the layer's one shared slice; the
            // folder's own root is a component only when it is all the folder
            // holds (else it is wiring).
            None if !split || is_folder_root(rel) => (join(layer), layer.to_string(), false),
            None => {
                let stem = file_stem(rest);
                (join(&format!("{layer}/{stem}")), stem.to_string(), true)
            }
        },
        Some((dir, _)) => (join(dir), dir.to_string(), false),
        None => {
            let stem = file_stem(inner);
            (join(stem), stem.to_string(), true)
        }
    }
}

/// The file that speaks for a layer folder — `domain/mod.rs`, `domain/index.ts`,
/// `domain/__init__.py`, or `domain.rs` beside `domain/` — in a container
/// whose style has that layer: the folder's path (`crates/ledger/src/domain/`).
/// When the folder holds other files, this one is the container's wiring
/// like a crate root, part of no component: a component is named for a job,
/// never for a layer. (A folder with nothing but its root stays one
/// component, named for the folder; there is nothing else to name it for.)
fn layer_root(container_dir: &str, rel: &str, layers: &[String], split: bool) -> Option<String> {
    if !split {
        return None;
    }
    let (_, inner) = inner_path(container_dir, rel);
    let root = &rel[..rel.len() - inner.len()];
    match inner.split_once('/') {
        Some((layer, rest)) if layers.iter().any(|l| l == layer) && !rest.contains('/') && is_folder_root(rel) => {
            Some(format!("{root}{layer}/"))
        }
        None if layers.iter().any(|l| l == file_stem(inner)) => Some(format!("{root}{}/", file_stem(inner))),
        _ => None,
    }
}

/// The layer folder a component path sits in, when its first directory under
/// the source root is named for one of `layers`.
fn layer_folder(container_dir: &str, path: &str, layers: &[String]) -> Option<String> {
    let (_, inner) = inner_path(container_dir, path);
    let first = inner.split('/').next()?;
    layers.iter().find(|l| *l == first).cloned()
}

struct Component {
    id: String,
    name: String,
    container_dir: String,
    files: Vec<String>,
    patterns: BTreeSet<String>,
}

pub fn derive_tree(input: &DeriveInput) -> DerivedTree {
    let s = input.structure;
    let styles = input.styles;
    let mut taken = HashSet::new();
    let mut model = ScryModel::new();
    let mut doc_files: BTreeMap<String, String> = BTreeMap::new();

    // Containers, deepest first so a nested package owns its files.
    let mut by_depth: Vec<&ContainerFacts> = input.containers.iter().collect();
    by_depth.sort_by_key(|c| std::cmp::Reverse(c.dir.len()));
    let owner = |rel: &str| -> Option<&ContainerFacts> {
        by_depth.iter().copied().find(|c| {
            c.dir.is_empty() || rel.strip_prefix(c.dir.as_str()).is_some_and(|r| r.starts_with('/'))
        })
    };
    let mut test_containers: HashSet<&str> = input
        .containers
        .iter()
        .filter(|c| is_test_container(c))
        .map(|c| c.dir.as_str())
        .collect();
    // A package holding nothing but test code is a test project too.
    let mut has_product: HashSet<&str> = HashSet::new();
    let mut has_any: HashSet<&str> = HashSet::new();
    for rel in input.lifts.keys() {
        if let Some(c) = owner(rel) {
            has_any.insert(c.dir.as_str());
            if !is_test_path(rel) {
                has_product.insert(c.dir.as_str());
            }
        }
    }
    for dir in has_any.difference(&has_product) {
        test_containers.insert(dir);
    }
    let is_test_file = |rel: &str| {
        is_test_path(rel) || owner(rel).is_some_and(|c| test_containers.contains(c.dir.as_str()))
    };

    let system_name = s.system.name.clone().unwrap_or_else(|| input.project_name.to_string());
    let system_id = stable_id("node", "system", &mut taken);
    let mut system = node(&system_id, Kind::System, &system_name, None);
    system.description = input.architecture.and_then(|a| markdown_parts(a).0);
    doc_files.insert(system_id.clone(), ARCHITECTURE_FILE.to_string());
    model.nodes.push(system);
    // The context level's nodes by their structure.toml name, for the
    // declared relationships between them.
    let mut context_ids: HashMap<&str, String> = HashMap::new();
    for person in &s.system.persons {
        let id = stable_id("node", &format!("person:{person}"), &mut taken);
        let mut n = node(&id, Kind::Person, s.context_name(person).unwrap_or(person), None);
        n.description = s.context_description(person).map(str::to_string);
        doc_files.insert(id.clone(), STRUCTURE_FILE.to_string());
        model.nodes.push(n);
        context_ids.insert(person, id);
    }
    for external in &s.system.externals {
        let id = stable_id("node", &format!("external:{external}"), &mut taken);
        let mut n = node(&id, Kind::System, s.context_name(external).unwrap_or(external), None);
        n.external = Some(true);
        n.description = s.context_description(external).map(str::to_string);
        doc_files.insert(id.clone(), STRUCTURE_FILE.to_string());
        model.nodes.push(n);
        context_ids.insert(external, id);
    }
    if let Some(name) = s.system.name.as_deref() {
        context_ids.insert(name, system_id.clone());
    }

    let layers_of = |dir: &str| -> Vec<String> {
        let dir = s.package_owner(dir).unwrap_or(dir);
        match input.containers.iter().find(|c| c.dir == dir).and_then(|c| s.container(&c.name, &c.dir)) {
            Some(k) if !k.layers.is_empty() => k.layers.clone(),
            Some(k) => k
                .style
                .as_deref()
                .and_then(|st| styles.get(st))
                .map(|d| d.layer_names().iter().map(|l| l.to_string()).collect())
                .unwrap_or_default(),
            None => Vec::new(),
        }
    };

    let mut container_ids: HashMap<&str, String> = HashMap::new();
    let mut containers_sorted: Vec<&ContainerFacts> = input
        .containers
        .iter()
        .filter(|c| !test_containers.contains(c.dir.as_str()))
        .collect();
    containers_sorted.sort_by(|a, b| a.dir.cmp(&b.dir));
    for c in &containers_sorted {
        let id = stable_id("node", &format!("container:{}", c.dir), &mut taken);
        let config = s.container(&c.name, &c.dir);
        let name = config.and_then(|k| k.name.clone()).unwrap_or_else(|| c.name.clone());
        let mut n = node(&id, Kind::Container, &name, Some(&system_id));
        n.technology = c.technology.clone();
        n.style = config.and_then(|k| k.style.clone());
        n.tooling = config.is_some_and(|k| k.tooling).then_some(true);
        let entries: Vec<&String> = input
            .lifts
            .keys()
            .filter(|rel| owner(rel).is_some_and(|o| o.dir == c.dir))
            .filter(|rel| {
                let (_, inner) = inner_path(&c.dir, rel);
                ENTRY_FILES.contains(&inner)
            })
            .collect();
        // One source for the description: the entry module doc, else the
        // manifest's, else structure.toml's. An entry file with no doc is
        // where a new description goes; with no entry file, structure.toml.
        let documented = entries.iter().find(|rel| input.lifts[**rel].module_description.is_some());
        let manifest = input.manifest_descriptions.get(&c.dir);
        let (description, source) = match (documented, manifest) {
            (Some(f), _) => (input.lifts[*f].module_description.clone(), f.to_string()),
            (None, Some((file, d))) => (Some(d.clone()), file.clone()),
            (None, None) => match (config.and_then(|k| k.description.clone()), entries.first()) {
                (Some(d), _) => (Some(d), STRUCTURE_FILE.to_string()),
                (None, Some(f)) => (None, f.to_string()),
                (None, None) => (None, STRUCTURE_FILE.to_string()),
            },
        };
        // An entry file that is also a component (`Program.cs`) ends its doc
        // with that component's layer; the container's description leaves it off.
        n.description = declared_layer(description, &layers_of(&c.dir)).0;
        doc_files.insert(id.clone(), source);
        let glob = if c.dir.is_empty() { "**".to_string() } else { format!("{}/**", c.dir) };
        model.boundaries.insert(id.clone(), vec![Source { pattern: glob, comment: None }]);
        model.nodes.push(n);
        container_ids.insert(c.dir.as_str(), id);
    }

    let cargo_dirs: HashSet<&str> = input
        .containers
        .iter()
        .filter(|c| {
            let manifest = if c.dir.is_empty() { "Cargo.toml".to_string() } else { format!("{}/Cargo.toml", c.dir) };
            input.all_files.contains(&manifest)
        })
        .map(|c| c.dir.as_str())
        .collect();
    // A crate's `src/lib.rs` and `src/main.rs` are its composition root: the
    // module list and the wiring, not a component. Their doc describes the
    // container, their definitions and tests sit on it, and no style asks
    // them for a layer.
    let crate_root = |rel: &str| {
        rel.ends_with(".rs")
            && owner(rel).is_some_and(|c| {
                cargo_dirs.contains(c.dir.as_str()) && matches!(inner_path(&c.dir, rel).1, "lib.rs" | "main.rs")
            })
    };

    // Whether a container's style reads the files loose in a layer folder as
    // components of their own (named for their jobs) or, when it isolates
    // its slices, as the layer's one shared slice.
    let splits_loose = |dir: &str| -> bool {
        let dir = s.package_owner(dir).unwrap_or(dir);
        input
            .containers
            .iter()
            .find(|c| c.dir == dir)
            .and_then(|c| s.container(&c.name, &c.dir))
            .and_then(|k| k.style.as_deref())
            .and_then(|st| styles.get(st))
            .is_none_or(|d| d.isolation != Isolation::Strict)
    };
    // A file that is wiring rather than a component: a crate root, or the
    // root of a layer folder.
    let layer_roots: HashSet<&str> = input
        .lifts
        .keys()
        .map(String::as_str)
        .filter(|rel| {
            owner(rel)
                .and_then(|c| layer_root(&c.dir, rel, &layers_of(&c.dir), splits_loose(&c.dir)))
                .is_some_and(|folder| input.lifts.keys().any(|o| o.as_str() != *rel && o.starts_with(&folder)))
        })
        .collect();
    let wiring = |rel: &str| crate_root(rel) || layer_roots.contains(rel);

    let mut edges_from: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in input.file_edges.iter().filter(|e| !e.guessed) {
        edges_from.entry(e.src.as_str()).or_default().push(e.dst.as_str());
    }

    // The layers a container's style gives its components, by container dir:
    // a package's are those of the container it is built into.
    // A package's components are the directories its entry points reach
    // through the import graph: the entries its manifest or page names, and
    // Cargo's conventional targets. An entry's top directory in the package
    // is a source root, all of it reached (a Rust module tree is declared,
    // not imported). A package with no entry found keeps every directory.
    let mut product_paths: HashMap<&str, HashSet<String>> = HashMap::new();
    for c in &containers_sorted {
        let owned = |f: &str| owner(f).is_some_and(|o| o.dir == c.dir);
        let within = |f: &'_ str| -> String { inner_of(&c.dir, f).to_string() };
        let cargo_target = |f: &str| {
            let inner = within(f);
            matches!(inner.as_str(), "src/lib.rs" | "src/main.rs")
                || inner.starts_with("src/bin/")
                || inner.starts_with("examples/")
        };
        let seeds: BTreeSet<&str> = input
            .lifts
            .keys()
            .map(String::as_str)
            .filter(|f| owned(f) && !is_test_file(f))
            .filter(|f| {
                c.entries.iter().any(|e| e == f) || (cargo_dirs.contains(c.dir.as_str()) && f.ends_with(".rs") && cargo_target(f))
            })
            .collect();
        if seeds.is_empty() {
            continue;
        }
        let roots: BTreeSet<String> =
            seeds.iter().filter_map(|f| within(f).split_once('/').map(|(top, _)| format!("{top}/"))).collect();
        let mut reached: HashSet<&str> = input
            .lifts
            .keys()
            .map(String::as_str)
            .filter(|f| owned(f) && roots.iter().any(|r| within(f).starts_with(r.as_str())))
            .chain(seeds.iter().copied())
            .collect();
        let mut queue: Vec<&str> = reached.iter().copied().collect();
        while let Some(f) = queue.pop() {
            for dst in edges_from.get(f).into_iter().flatten() {
                if reached.insert(dst) {
                    queue.push(dst);
                }
            }
        }
        let layers = layers_of(&c.dir);
        let split = splits_loose(&c.dir);
        let paths = reached.iter().filter(|f| owned(f)).map(|f| component_of(&c.dir, f, &layers, split).0).collect();
        product_paths.insert(c.dir.as_str(), paths);
    }

    // Components: every product file's module or top directory. What no
    // entry reaches, and a tool's config, is the container's tooling.
    let mut components: BTreeMap<String, Component> = BTreeMap::new();
    let mut file_component: HashMap<&str, String> = HashMap::new();
    let mut tooling: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for rel in input.lifts.keys() {
        if is_test_file(rel) || wiring(rel) {
            continue;
        }
        let Some(c) = owner(rel) else { continue };
        let Some(container_id) = container_ids.get(c.dir.as_str()) else { continue };
        let (path, name, one_file) = component_of(&c.dir, rel, &layers_of(&c.dir), splits_loose(&c.dir));
        let unreached = product_paths.get(c.dir.as_str()).is_some_and(|paths| !paths.contains(&path));
        if unreached || is_tool_config(&c.dir, rel) {
            tooling.entry(container_id.clone()).or_default().push(rel.clone());
            continue;
        }
        let comp = components.entry(path.clone()).or_insert_with(|| Component {
            id: String::new(),
            name,
            container_dir: c.dir.clone(),
            files: Vec::new(),
            patterns: BTreeSet::new(),
        });
        comp.files.push(rel.clone());
        comp.patterns.insert(if one_file { rel.clone() } else { format!("{path}/**") });
        file_component.insert(rel.as_str(), path);
    }

    // Where each test file's claims go, by level.
    let mut homes: Vec<(&String, &FileLift, ClaimLevel, Home)> = Vec::new();
    for (rel, lift) in input.lifts {
        if lift.tests.is_empty() {
            continue;
        }
        let own = owner(rel);
        let level = s.configured_level(rel).unwrap_or_else(|| {
            // Cargo's convention: a crate's `tests/` directory is integration.
            let cargo_tests = !s.integration_configured()
                && rel.ends_with(".rs")
                && own.is_some_and(|c| {
                    cargo_dirs.contains(c.dir.as_str()) && {
                        let prefix = if c.dir.is_empty() { "tests/".to_string() } else { format!("{}/tests/", c.dir) };
                        rel.starts_with(&prefix)
                    }
                });
            if cargo_tests { ClaimLevel::Container } else { ClaimLevel::Component }
        });
        let target_container = own
            .filter(|c| container_ids.contains_key(c.dir.as_str()))
            .map(|c| c.dir.clone())
            .or_else(|| own.and_then(|c| tested_container(c, input, &container_ids, &edges_from, rel, &owner)));
        let home = match (level, target_container) {
            (ClaimLevel::System, _) | (_, None) => Home::System,
            (ClaimLevel::Container, Some(dir)) => Home::Container(dir),
            (ClaimLevel::Component, Some(dir)) if wiring(rel) => Home::Container(dir),
            (ClaimLevel::Component, Some(dir)) => {
                unit_home(rel, &dir, &layers_of(&dir), splits_loose(&dir), &components, &file_component, &edges_from)
                    .unwrap_or_else(|| Home::TestStem(dir, tested_stem(file_name(rel))))
            }
        };
        homes.push((rel, lift, level, home));
    }

    // A product file with a module doc is a sub-component of its directory
    // component: the doc declares it one, tested or not. Unless it is that
    // directory's root, whose doc describes the directory itself, or the
    // component is that one file (a job file loose in a layer folder).
    let sub_files: BTreeSet<&str> = file_component
        .keys()
        .copied()
        .filter(|f| {
            let comp = &components[&file_component[f]];
            input.lifts[*f].module_description.is_some()
                && inner_path(&comp.container_dir, f).1.contains('/')
                && !is_folder_root(f)
                && !comp.patterns.contains(*f)
        })
        .collect();

    for (path, comp) in components.iter_mut() {
        comp.id = stable_id("node", &format!("component:{path}"), &mut taken);
        let container = &container_ids[comp.container_dir.as_str()];
        // `[components]` keys a component by its path as its boundary shows
        // it: the directory, or the file of a one-file module.
        let name = comp
            .patterns
            .iter()
            .find_map(|p| s.component_name(p.strip_suffix("/**").unwrap_or(p)))
            .unwrap_or(&comp.name);
        let mut n = node(&comp.id, Kind::Component, name, Some(container));
        let layers = layers_of(&comp.container_dir);
        // The module doc of the component's root: `domain/mod.rs`,
        // `domain.rs`, `index.ts`, `__init__.py`, or a one-file module.
        let roots: Vec<&String> = comp
            .files
            .iter()
            .filter(|rel| {
                let name = file_name(rel);
                let in_dir = rel.strip_prefix(path.as_str()).and_then(|r| r.strip_prefix('/'));
                in_dir.is_some_and(|r| !r.contains('/') && is_folder_root(rel))
                    || (rel.rsplit_once('.').is_some_and(|(no_ext, _)| no_ext == path) && !ENTRY_FILES.contains(&name))
            })
            .collect();
        let doc_file = roots.iter().find(|rel| input.lifts[**rel].module_description.is_some()).or(roots.first());
        let key = comp.patterns.iter().map(|p| p.strip_suffix("/**").unwrap_or(p)).find(|k| s.components.contains_key(*k));
        let doc = doc_file.and_then(|rel| input.lifts[*rel].module_description.clone());
        // A component with no root file has no module doc to hold its
        // description; structure.toml holds it.
        let doc = match (&doc, doc_file) {
            (None, None) => key.and_then(|k| s.component_description(k)).map(str::to_string),
            _ => doc,
        };
        doc_files.insert(comp.id.clone(), doc_file.map_or(STRUCTURE_FILE.to_string(), |f| f.to_string()));
        // A layer the doc declares wins; otherwise a directory named after
        // one of the style's layers is that layer.
        let (description, declared) = declared_layer(doc, &layers);
        n.description = description;
        // A one-file component that is its container's entry file gave its
        // description to the container; its doc still declares its layer.
        let entry = comp.files.iter().next().filter(|f| roots.is_empty() && comp.files.len() == 1 && ENTRY_FILES.contains(&file_name(f)));
        let entry_layer = || declared_layer(entry.and_then(|f| input.lifts.get(f.as_str())?.module_description.clone()), &layers).1;
        n.layer = declared.or_else(entry_layer).or_else(|| layer_folder(&comp.container_dir, path, &layers));
        model.boundaries.insert(
            comp.id.clone(),
            comp.patterns.iter().map(|p| Source { pattern: p.clone(), comment: None }).collect(),
        );
        model.nodes.push(n);
    }
    let mut sub_ids: HashMap<&str, String> = HashMap::new();
    for f in &sub_files {
        let id = stable_id("node", &format!("subcomponent:{f}"), &mut taken);
        let comp = &components[&file_component[f]];
        let mut n = node(&id, Kind::Component, s.component_name(f).unwrap_or(file_stem(f)), Some(&comp.id));
        let (description, declared) =
            declared_layer(input.lifts[*f].module_description.clone(), &layers_of(&comp.container_dir));
        n.description = description;
        doc_files.insert(id.clone(), f.to_string());
        // A file split out of its directory's component sits on that
        // directory's layer, so the style checks its imports like the rest,
        // unless its own doc declares another.
        n.layer = declared.or_else(|| model.nodes.iter().find(|p| p.id == comp.id).and_then(|p| p.layer.clone()));
        model.boundaries.insert(id.clone(), vec![Source { pattern: f.to_string(), comment: None }]);
        model.nodes.push(n);
        sub_ids.insert(f, id);
    }
    // A test whose code under test cannot be found gets a component of its
    // own, named after its file, on the container it belongs to.
    let mut stem_ids: BTreeMap<(String, String), String> = BTreeMap::new();
    for (rel, _, _, home) in &homes {
        let Home::TestStem(dir, stem) = home else { continue };
        let key = (dir.clone(), stem.clone());
        let id = stem_ids.entry(key).or_insert_with(|| {
            let id = stable_id("node", &format!("testcomponent:{dir}/{stem}"), &mut taken);
            model.nodes.push(node(&id, Kind::Component, stem, Some(&container_ids[dir.as_str()])));
            id
        });
        model
            .boundaries
            .entry(id.clone())
            .or_default()
            .push(Source { pattern: rel.to_string(), comment: None });
    }

    // Symbols: outermost definitions of product files, test code left out;
    // a crate root's sit on its container. Each carries its doc comment, and
    // a data shape its fields, a React component its props, typed and
    // documented as written.
    let mut file_symbols: HashMap<&str, Vec<(&str, usize)>> = HashMap::new();
    for f in input.files {
        let parent = match file_component.get(f.rel_path.as_str()) {
            Some(path) => sub_ids.get(f.rel_path.as_str()).unwrap_or(&components[path].id).clone(),
            None if wiring(&f.rel_path) => match owner(&f.rel_path).and_then(|c| container_ids.get(c.dir.as_str())) {
                Some(id) => id.clone(),
                None => continue,
            },
            None => continue,
        };
        let lift = input.lifts.get(&f.rel_path);
        let in_test = |line: u32| {
            lift.is_some_and(|l| {
                l.test_spans.iter().any(|&(a, b)| a <= line && line <= b)
                    || l.tests.iter().any(|t| t.line <= line && line <= t.end_line)
            })
        };
        let mut open_end = 0u32;
        for sym in &f.symbols {
            if sym.start_line <= open_end {
                continue;
            }
            open_end = sym.end_line;
            if in_test(sym.start_line) {
                continue;
            }
            let id = stable_id("node", &format!("symbol:{}#{}", f.rel_path, sym.name), &mut taken);
            let mut n = node(&id, Kind::Symbol, &sym.name, Some(&parent));
            n.description = sym.doc.clone();
            if sym.is_data_shape || sym.is_component {
                n.properties = if sym.members.is_empty() {
                    sym.fields.iter().map(|name| property(&Member { name: name.clone(), ..Default::default() })).collect()
                } else {
                    sym.members.iter().map(property).collect()
                };
            }
            if sym.is_component {
                n.technology = Some(REACT_COMPONENT.to_string());
            }
            file_symbols.entry(f.rel_path.as_str()).or_default().push((sym.name.as_str(), model.nodes.len()));
            model.source_map.insert(
                id.clone(),
                vec![SourceLocation {
                    pattern: f.rel_path.clone(),
                    symbol: Some(sym.name.clone()),
                    line: Some(sym.start_line),
                    end_line: Some(sym.end_line),
                }],
            );
            model.nodes.push(n);
        }
    }

    // Claims onto their homes.
    let mut claims = Vec::new();
    let node_index: HashMap<String, usize> =
        model.nodes.iter().enumerate().map(|(i, n)| (n.id.clone(), i)).collect();
    for (rel, lift, level, home) in &homes {
        let node_id = match home {
            Home::File(f) => sub_ids
                .get(f.as_str())
                .unwrap_or(&components[&file_component[f.as_str()]].id)
                .clone(),
            Home::Component(path) => components[path].id.clone(),
            Home::Container(dir) => container_ids[dir.as_str()].clone(),
            Home::TestStem(dir, stem) => stem_ids[&(dir.clone(), stem.clone())].clone(),
            Home::System => system_id.clone(),
        };
        // The files whose symbols this file's tests can exercise: its own
        // (an inline test module) and the files it imports.
        let reachable: BTreeSet<&str> = std::iter::once(rel.as_str())
            .chain(edges_from.get(rel.as_str()).into_iter().flatten().copied())
            .collect();
        for t in &lift.tests {
            let id = stable_id("resp", &format!("claim:{rel}#{}", t.junit_name), &mut taken);
            for f in &reachable {
                for &(name, idx) in file_symbols.get(f).into_iter().flatten() {
                    if name.len() >= 3 && t.names.contains(name) {
                        model.nodes[idx].exercised_by.push(id.clone());
                    }
                }
            }
            let idx = node_index[&node_id];
            model.nodes[idx].claims.push(Claim {
                id: id.clone(),
                statement: t.description.clone(),
                concerns: scryer_core::concerns::concern_tags(&t.concerns),
                decisions: t.decisions.clone(),
            });
            model.test_map.insert(
                id.clone(),
                vec![SourceLocation {
                    pattern: rel.to_string(),
                    symbol: Some(t.identifier.clone()),
                    line: Some(t.line),
                    end_line: Some(t.end_line),
                }],
            );
            // The file the test exercises: an edit there ages its verdict.
            if let Home::File(f) = home {
                model.source_map.insert(
                    id.clone(),
                    vec![SourceLocation { pattern: f.clone(), symbol: None, line: None, end_line: None }],
                );
            }
            claims.push(DerivedClaim {
                id,
                node_id: node_id.clone(),
                level: *level,
                file: rel.to_string(),
                line: t.line,
                identifier: t.identifier.clone(),
                description: t.description.clone(),
                concerns: t.concerns.clone(),
                decisions: t.decisions.clone(),
                junit_name: t.junit_name.clone(),
                planned: t.planned,
            });
        }
    }

    // Links: the import graph between components and between containers. A
    // crate root (lib.rs, main.rs) is its container, not a component, but
    // what it imports is the container's dependency all the same: its edges
    // link the container itself, to the other side's component.
    let endpoint = |f: &str| -> Option<(&str, Option<&String>)> {
        match file_component.get(f) {
            Some(path) => Some((components[path].container_dir.as_str(), Some(&components[path].id))),
            None if wiring(f) => owner(f).map(|c| (c.dir.as_str(), None)),
            None => None,
        }
    };
    let layer_of: HashMap<String, String> =
        model.nodes.iter().filter_map(|n| Some((n.id.clone(), n.layer.clone()?))).collect();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for e in input.file_edges.iter().filter(|e| !e.guessed) {
        let (Some((da, ca)), Some((db, cb))) = (endpoint(e.src.as_str()), endpoint(e.dst.as_str())) else {
            continue;
        };
        if da == db {
            // Inside one container only components link; its root wiring
            // its own modules is no dependency. Two components of one layer
            // are siblings: one uses the other's public surface.
            if let (Some(ca), Some(cb)) = (ca, cb) {
                if ca != cb {
                    let kind = match layer_of.get(ca.as_str()) {
                        Some(l) if layer_of.get(cb.as_str()) == Some(l) => LinkKind::Uses,
                        _ => LinkKind::Depends,
                    };
                    push_link(&mut model, &mut seen, &mut taken, ca, cb, Some(kind), "");
                }
            }
            continue;
        }
        let (sa, sb) = (&container_ids[da], &container_ids[db]);
        push_link(&mut model, &mut seen, &mut taken, sa, sb, None, "");
        push_link(&mut model, &mut seen, &mut taken, ca.unwrap_or(sa), cb.unwrap_or(sb), Some(LinkKind::Depends), "");
    }

    // Tauri's IPC: a frontend calls its Rust host through `invoke`, never an
    // import, so the import graph has no edge between them. A JS/TS container
    // whose files import `@tauri-apps/api` invokes the commands of the repo's
    // crate on `tauri` — the app, the one building with `tauri-build`, when
    // several crates are on it.
    let depends_on = |c: &ContainerFacts, package: &str| {
        cargo_dirs.contains(c.dir.as_str()) && c.packages.iter().any(|p| p == package)
    };
    let mut hosts: Vec<&ContainerFacts> =
        containers_sorted.iter().copied().filter(|c| depends_on(c, "tauri")).collect();
    if hosts.iter().any(|c| depends_on(c, "tauri-build")) {
        hosts.retain(|c| depends_on(c, "tauri-build"));
    }
    let fronts: BTreeSet<&str> = input
        .external_imports
        .iter()
        .filter(|i| i.package == "@tauri-apps/api" && !is_test_file(&i.file))
        .filter_map(|i| owner(&i.file))
        .map(|c| c.dir.as_str())
        .filter(|d| container_ids.contains_key(d))
        .collect();
    for front in &fronts {
        for host in hosts.iter().filter(|h| h.dir != *front) {
            let (a, b) = (&container_ids[front], &container_ids[host.dir.as_str()]);
            push_link(&mut model, &mut seen, &mut taken, a, b, None, "invokes commands");
        }
    }

    // Declared links: the relationships structure.toml gives, and what a
    // container says it uses. Facts the config states, not read off imports.
    // An end is any node: the system, a person or an external by its key, a
    // container by its key or name, a component by its path, a symbol as
    // `file#Name`. Each link sits on the nodes it names, which may be on
    // different levels, never a node and its own ancestor (C4 relates no
    // element to what contains it). Every pair of their ancestors that is
    // not one inside the other has the link too, with its label: what a
    // component does, its container and system do, on each map above.
    let parent_of: HashMap<String, String> =
        model.nodes.iter().filter_map(|n| Some((n.id.clone(), n.parent_id.clone()?))).collect();
    let line_of = |id: &str| -> Vec<String> {
        let mut line = vec![id.to_string()];
        while let Some(p) = parent_of.get(line.last().unwrap()) {
            line.push(p.clone());
        }
        line
    };
    let kind_of: HashMap<&str, Kind> = model.nodes.iter().map(|n| (n.id.as_str(), n.kind)).collect();
    let resolve = |name: &str| -> Option<String> {
        if let Some(id) = context_ids.get(name) {
            return Some(id.clone());
        }
        if let Some(c) = containers_sorted.iter().find(|c| {
            c.dir == name || c.name == name || s.container(&c.name, &c.dir).and_then(|k| k.name.as_deref()) == Some(name)
        }) {
            return Some(container_ids[c.dir.as_str()].clone());
        }
        if let Some((file, symbol)) = name.split_once('#') {
            return model.source_map.iter().find_map(|(id, locs)| {
                (kind_of.get(id.as_str()) == Some(&Kind::Symbol)
                    && locs.iter().any(|l| l.pattern == file && l.symbol.as_deref() == Some(symbol)))
                .then(|| id.clone())
            });
        }
        let dir = format!("{}/**", name.trim_end_matches('/'));
        model.boundaries.iter().find_map(|(id, sources)| {
            (kind_of.get(id.as_str()) == Some(&Kind::Component)
                && sources.iter().any(|src| src.pattern == name || src.pattern == dir))
            .then(|| id.clone())
        })
    };
    let mut related: HashSet<&str> = HashSet::new();
    let mut declared: Vec<(String, String, String)> = Vec::new();
    let declare = |src: &str, dst: &str, label: &str, problems: &mut Vec<String>| {
        let (Some(a), Some(b)) = (resolve(src), resolve(dst)) else {
            let missing = if resolve(src).is_none() { src } else { dst };
            problems.push(format!(
                "structure.toml: \"{missing}\" names no node: not the system, a person or an external under [system], a container, a component's path, or a symbol as file#Name"
            ));
            return None;
        };
        if line_of(&a).contains(&b) || line_of(&b).contains(&a) {
            problems.push(format!(
                "structure.toml: relates \"{src}\" to \"{dst}\", which contains it or sits inside it; C4 relates no element to its own parent or child"
            ));
            return None;
        }
        Some((a, b, label.to_string()))
    };
    let mut problems: Vec<String> = Vec::new();
    for (src, dst, label) in s.relationships() {
        related.insert(src);
        related.insert(dst);
        if let Some(l) = declare(src, dst, label.unwrap_or_default(), &mut problems) {
            declared.push(l);
        }
    }
    for c in &containers_sorted {
        let Some(config) = s.container(&c.name, &c.dir) else { continue };
        for u in &config.uses {
            related.insert(u.to());
            if let Some(l) = declare(&c.dir, u.to(), u.label().unwrap_or_default(), &mut problems) {
                declared.push(l);
            }
        }
    }
    for (a, b, label) in &declared {
        push_declared(&mut model, &mut seen, &mut taken, a, b, label);
    }
    for (a, b, label) in &declared {
        let (la, lb) = (line_of(a), line_of(b));
        for x in &la {
            for y in &lb {
                if (x == a && y == b) || la.contains(y) || lb.contains(x) {
                    continue;
                }
                // Implied, not declared: it only names a link that has no label.
                push_link(&mut model, &mut seen, &mut taken, x, y, None, "");
                if let Some(l) = model.links.iter_mut().find(|l| &l.src == x && &l.dst == y && l.label.is_empty()) {
                    l.label = label.to_string();
                }
            }
        }
    }
    // An actor nothing relates is still the system's: a person uses it, and
    // it uses an external. Unlabelled, since nothing says how.
    for person in s.system.persons.iter().filter(|p| !related.contains(p.as_str())) {
        push_link(&mut model, &mut seen, &mut taken, &context_ids[person.as_str()], &system_id, None, "");
    }
    for external in s.system.externals.iter().filter(|e| !related.contains(e.as_str())) {
        push_link(&mut model, &mut seen, &mut taken, &system_id, &context_ids[external.as_str()], None, "");
    }

    // A container built from several packages takes them in.
    let absorbed: HashMap<String, String> = s
        .containers
        .iter()
        .filter_map(|(key, k)| Some((container_ids.get(key.as_str())?, &k.packages)))
        .flat_map(|(into, packages)| {
            packages.iter().filter_map(|p| container_ids.get(p.as_str())).map(move |from| (from.clone(), into.clone()))
        })
        .collect();
    absorb_packages(&mut model, &mut claims, &absorbed);

    // A container another uses as one of its layers.
    let container_id = |key: &str| {
        let id = container_ids
            .get(key)
            .or_else(|| containers_sorted.iter().find(|c| c.name == key).and_then(|c| container_ids.get(c.dir.as_str())))?;
        Some(absorbed.get(id).unwrap_or(id).clone())
    };
    for (key, k) in s.containers.iter().filter(|(_, k)| !k.as_layer.is_empty()) {
        let Some(id) = container_id(key) else { continue };
        let as_layer: BTreeMap<String, String> = k
            .as_layer
            .iter()
            .filter_map(|(other, layer)| Some((container_id(other)?, layer.clone())))
            .filter(|(other, _)| *other != id)
            .collect();
        if let Some(n) = model.nodes.iter_mut().find(|n| n.id == id) {
            n.as_layer = as_layer;
        }
    }

    let planned_ids: HashSet<&str> = claims.iter().filter(|c| c.planned).map(|c| c.id.as_str()).collect();
    let mut committed = model.clone();
    for n in committed.nodes.iter_mut() {
        n.claims.retain(|r| !planned_ids.contains(r.id.as_str()));
        n.exercised_by.retain(|id| !planned_ids.contains(id.as_str()));
    }
    committed.test_map.retain(|id, _| !planned_ids.contains(id.as_str()));
    // A crate root maps to its crate, so code no test reaches there is dark
    // like any other.
    let file_nodes: BTreeMap<String, String> = file_component
        .iter()
        .map(|(f, path)| (f.to_string(), sub_ids.get(f).unwrap_or(&components[path].id).clone()))
        .chain(input.lifts.keys().filter(|f| wiring(f)).filter_map(|f| {
            let id = owner(f).and_then(|c| container_ids.get(c.dir.as_str()))?;
            Some((f.clone(), id.clone()))
        }))
        .collect();
    // Layer position asks nothing of what sits outside a container's source
    // root — build scripts, tool configs, examples, benches — nor of a
    // component named after an orphan test file.
    let has_src: HashSet<&str> = input
        .lifts
        .keys()
        .filter_map(|f| owner(f).filter(|c| inner_path(&c.dir, f).0.ends_with("src")).map(|c| c.dir.as_str()))
        .collect();
    let outside_source = |f: &str| {
        let Some(c) = owner(f) else { return false };
        let within = if c.dir.is_empty() { f } else { f.strip_prefix(c.dir.as_str()).and_then(|r| r.strip_prefix('/')).unwrap_or(f) };
        let aux = ["examples/", "benches/"].iter().any(|d| within.starts_with(d));
        if has_src.contains(c.dir.as_str()) {
            !within.starts_with("src/")
        } else {
            let name = file_name(within);
            aux || (!within.contains('/') && (name == "build.rs" || name.contains(".config.") || name.starts_with("tsconfig")))
        }
    };
    let outside: HashSet<&str> =
        components.values().filter(|c| c.files.iter().all(|f| outside_source(f))).map(|c| c.id.as_str()).collect();
    // What sits outside the source root is dev tooling: on the map, apart
    // from the product's layers.
    for n in model.nodes.iter_mut().filter(|n| outside.contains(n.id.as_str())) {
        n.tooling = Some(true);
    }
    let file_nodes: BTreeMap<String, String> =
        file_nodes.into_iter().map(|(f, id)| (f, absorbed.get(&id).cloned().unwrap_or(id))).collect();
    let mut merged_tooling: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (id, files) in tooling {
        merged_tooling.entry(absorbed.get(&id).cloned().unwrap_or(id)).or_default().extend(files);
    }
    let tooling = merged_tooling;
    let mut layer_exempt: Vec<String> =
        outside.iter().map(|id| id.to_string()).chain(stem_ids.values().cloned()).collect();
    layer_exempt.sort();
    // Dark code: product files no test exercises. Only a test file with a
    // test that runs (not a todo, skip or `todo!()` stub) reaches code, and
    // only through imports that run it: a type-only import names a file's
    // types without executing a line of it. Claim placement still reads
    // every import, type imports included.
    let mut runs_from: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in input.file_edges.iter().filter(|e| !e.guessed && !e.type_only) {
        runs_from.entry(e.src.as_str()).or_default().push(e.dst.as_str());
    }
    let mut reached: HashSet<&str> = homes
        .iter()
        .filter(|(_, lift, ..)| lift.tests.iter().any(|t| !t.planned))
        .map(|(rel, ..)| rel.as_str())
        .collect();
    let mut queue: Vec<&str> = reached.iter().copied().collect();
    while let Some(f) = queue.pop() {
        for dst in runs_from.get(f).into_iter().flatten() {
            if reached.insert(dst) {
                queue.push(dst);
            }
        }
    }
    // A barrel (mod.rs, lib.rs, index.ts, __init__.py) is reached when
    // anything it re-exports is: tests import the module's items, which
    // resolve past the barrel to the files defining them. What it re-exports
    // is what it imports, and for a Rust module root also every file of the
    // module it declares. Nested barrels settle over a few passes.
    let barrels: Vec<&str> = file_nodes.keys().map(String::as_str).filter(|f| is_barrel(f)).collect();
    loop {
        let mut grew = false;
        for &b in &barrels {
            if reached.contains(b) {
                continue;
            }
            let module_dir = b.rsplit_once('/').map(|(dir, _)| format!("{dir}/")).unwrap_or_default();
            let rust_root = b.ends_with(".rs");
            let reexported = runs_from.get(b).into_iter().flatten().any(|d| reached.contains(d))
                || (rust_root && reached.iter().any(|r| *r != b && r.starts_with(&module_dir) && r.ends_with(".rs")));
            if reexported {
                reached.insert(b);
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    let dark_files: Vec<String> =
        file_nodes.keys().filter(|f| !reached.contains(f.as_str())).cloned().collect();
    // The test-only projects that depend on each container: where its tests
    // build and run.
    let mut test_projects: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for t in input.containers.iter().filter(|c| test_containers.contains(c.dir.as_str())) {
        for dep in &t.dep_dirs {
            if let Some(id) = container_ids.get(dep.as_str()) {
                let id = absorbed.get(id).cloned().unwrap_or_else(|| id.clone());
                test_projects.entry(id).or_default().push(t.dir.clone());
            }
        }
    }
    let placed = super::decisions::place(input.decisions, &file_nodes, input.file_prints, &model);
    committed.decisions = placed.clone();
    model.decisions = placed;
    DerivedTree {
        fingerprint: input.fingerprint,
        committed,
        planned: model,
        claims,
        file_nodes,
        doc_files,
        dark_files,
        style_violations: Vec::new(),
        layer_exempt,
        structure_problems: problems,
        tooling,
        test_projects,
    }
}

/// Fold each package container into the container built from it: its
/// components, claims and boundary move over, its links follow it, and a
/// link between two packages of one container is no longer between
/// containers.
fn absorb_packages(model: &mut ScryModel, claims: &mut [DerivedClaim], absorbed: &HashMap<String, String>) {
    if absorbed.is_empty() {
        return;
    }
    let to = |id: &str| absorbed.get(id).map_or(id, String::as_str).to_string();
    let mut moved_claims = Vec::new();
    let mut technology = HashMap::new();
    for n in model.nodes.iter().filter(|n| absorbed.contains_key(&n.id)) {
        moved_claims.extend(n.claims.iter().cloned().map(|r| (to(&n.id), r)));
        if let Some(t) = &n.technology {
            technology.entry(to(&n.id)).or_insert_with(|| t.clone());
        }
    }
    model.nodes.retain(|n| !absorbed.contains_key(&n.id));
    for n in model.nodes.iter_mut() {
        if let Some(p) = n.parent_id.as_deref().filter(|p| absorbed.contains_key(*p)) {
            n.parent_id = Some(to(p));
        }
        n.claims.extend(moved_claims.iter().filter(|(into, _)| *into == n.id).map(|(_, r)| r.clone()));
        if n.technology.is_none() {
            n.technology = technology.get(&n.id).cloned();
        }
    }
    for (from, into) in absorbed {
        if let Some(globs) = model.boundaries.remove(from) {
            model.boundaries.entry(into.clone()).or_default().extend(globs);
        }
    }
    let mut seen = HashSet::new();
    model.links.retain_mut(|l| {
        l.src = to(&l.src);
        l.dst = to(&l.dst);
        l.src != l.dst && seen.insert((l.src.clone(), l.dst.clone(), l.label.clone()))
    });
    for c in claims.iter_mut() {
        c.node_id = to(&c.node_id);
    }
}

/// A file whose job is to gather and re-export a module: a Rust module or
/// crate root, a TS/JS index, a Python package init.
fn is_barrel(rel: &str) -> bool {
    matches!(
        file_name(rel),
        "mod.rs" | "lib.rs" | "index.ts" | "index.tsx" | "index.js" | "index.jsx" | "index.mjs" | "__init__.py"
    )
}

/// The product container a test project exercises: the one its name drops
/// the test suffix to, else its only declared project reference, else the
/// referenced one its imports reach most, else its first reference.
fn tested_container<'a>(
    test_container: &ContainerFacts,
    input: &DeriveInput,
    container_ids: &HashMap<&str, String>,
    edges_from: &HashMap<&str, Vec<&str>>,
    rel: &str,
    owner: &dyn Fn(&str) -> Option<&'a ContainerFacts>,
) -> Option<String> {
    let lower = test_container.name.to_lowercase();
    let bare = [".tests", "-tests", "_tests", ".test", "tests"]
        .iter()
        .find_map(|suf| lower.strip_suffix(suf))
        .unwrap_or(&lower)
        .to_string();
    if let Some(c) = input
        .containers
        .iter()
        .find(|c| container_ids.contains_key(c.dir.as_str()) && c.name.to_lowercase() == bare)
    {
        return Some(c.dir.clone());
    }
    // Only what the test project declares it references, when it declares.
    let deps: Vec<&String> =
        test_container.dep_dirs.iter().filter(|d| container_ids.contains_key(d.as_str())).collect();
    if let [only] = deps.as_slice() {
        return Some(only.to_string());
    }
    let allowed = |dir: &str| deps.is_empty() || deps.iter().any(|d| d.as_str() == dir);
    // The test file's own imports, else those of its whole test project.
    let reached = |sources: &mut dyn Iterator<Item = &str>| -> Option<String> {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for src in sources {
            for dst in edges_from.get(src).into_iter().flatten() {
                if let Some(c) = owner(dst)
                    .filter(|c| container_ids.contains_key(c.dir.as_str()) && allowed(&c.dir))
                {
                    *counts.entry(c.dir.as_str()).or_default() += 1;
                }
            }
        }
        counts
            .into_iter()
            .max_by_key(|&(dir, n)| (n, std::cmp::Reverse(dir)))
            .map(|(dir, _)| dir.to_string())
    };
    let siblings = input
        .lifts
        .keys()
        .map(String::as_str)
        .filter(|f| owner(f).is_some_and(|c| c.dir == test_container.dir));
    if let Some(dir) = reached(&mut std::iter::once(rel)).or_else(|| reached(&mut { siblings })) {
        return Some(dir);
    }
    test_container
        .dep_dirs
        .iter()
        .find(|d| container_ids.contains_key(d.as_str()))
        .cloned()
}

/// Where a test file's claims nest.
enum Home {
    /// The product file under test (a sub-component when it has a doc).
    File(String),
    Component(String),
    Container(String),
    /// A component named after a test file whose code under test is unknown.
    TestStem(String, String),
    System,
}

/// The code a unit test exercises: its own file when the test is inline,
/// else the product file its name mirrors (nearest directory first), else
/// the component of its own directory, else the most-imported file of the
/// component its imports reach most.
fn unit_home(
    rel: &str,
    container_dir: &str,
    layers: &[String],
    split: bool,
    components: &BTreeMap<String, Component>,
    file_component: &HashMap<&str, String>,
    edges_from: &HashMap<&str, Vec<&str>>,
) -> Option<Home> {
    if file_component.contains_key(rel) {
        return Some(Home::File(rel.to_string()));
    }
    let in_container = |f: &str| components[&file_component[f]].container_dir == container_dir;
    let stem = tested_stem(file_name(rel));
    let shared_dirs = |f: &str| {
        f.split('/').zip(rel.split('/')).take_while(|(a, b)| a == b).count()
    };
    let mirrored = file_component
        .keys()
        .filter(|f| file_stem(f) == stem && in_container(f))
        .max_by_key(|f| (shared_dirs(f), std::cmp::Reverse(**f)));
    if let Some(f) = mirrored {
        return Some(Home::File(f.to_string()));
    }
    // A colocated test file sits in its component's directory.
    let (own_path, _, _) = component_of(container_dir, rel, layers, split);
    if inner_path(container_dir, rel).1.contains('/') && components.contains_key(&own_path) {
        return Some(Home::Component(own_path));
    }
    // The component the test's imports reach most: in its own container
    // first, else in whichever container of the repo they reach.
    let most_imported = |within: &dyn Fn(&str) -> bool| -> Option<Home> {
        let mut by_component: BTreeMap<&String, usize> = BTreeMap::new();
        let mut by_file: BTreeMap<&str, usize> = BTreeMap::new();
        for dst in edges_from.get(rel).into_iter().flatten() {
            if let Some(path) = file_component.get(dst).filter(|_| within(dst)) {
                *by_component.entry(path).or_default() += 1;
                *by_file.entry(dst).or_default() += 1;
            }
        }
        let (top, _) = by_component.into_iter().max_by_key(|&(path, n)| (n, std::cmp::Reverse(path)))?;
        by_file
            .into_iter()
            .filter(|(f, _)| &file_component[f] == top)
            .max_by_key(|&(f, n)| (n, std::cmp::Reverse(f)))
            .map(|(f, _)| Home::File(f.to_string()))
    };
    most_imported(&in_container).or_else(|| most_imported(&|_| true))
}

fn push_link(
    model: &mut ScryModel,
    seen: &mut HashSet<(String, String)>,
    taken: &mut HashSet<String>,
    src: &str,
    dst: &str,
    kind: Option<LinkKind>,
    label: &str,
) {
    push_link_as(model, seen, taken, src, dst, kind, label, false);
}

/// A link `structure.toml` declares: it takes the place of one the imports
/// drew between the same two nodes, and fills in the label of one implied
/// above, without overwriting another declared label there.
fn push_declared(model: &mut ScryModel, seen: &mut HashSet<(String, String)>, taken: &mut HashSet<String>, src: &str, dst: &str, label: &str) {
    push_link_as(model, seen, taken, src, dst, None, label, true);
}

#[allow(clippy::too_many_arguments)]
fn push_link_as(
    model: &mut ScryModel,
    seen: &mut HashSet<(String, String)>,
    taken: &mut HashSet<String>,
    src: &str,
    dst: &str,
    kind: Option<LinkKind>,
    label: &str,
    declared: bool,
) {
    if !seen.insert((src.to_string(), dst.to_string())) {
        if declared {
            if let Some(l) = model.links.iter_mut().find(|l| l.src == src && l.dst == dst && !l.declared) {
                l.declared = true;
                l.label = label.to_string();
            }
        }
        return;
    }
    let id = stable_id("link", &format!("{src}->{dst}"), taken);
    model.links.push(Link {
        id,
        src: src.to_string(),
        dst: dst.to_string(),
        label: label.to_string(),
        method: None,
        kind,
        declared,
    });
}

fn node(id: &str, kind: Kind, name: &str, parent: Option<&str>) -> Node {
    Node {
        id: id.to_string(),
        kind,
        name: name.to_string(),
        parent_id: parent.map(str::to_string),
        external: None,
        technology: None,
        description: None,
        claims: Vec::new(),
        properties: Vec::new(),
        icon: None,
        position: None,
        style: None,
        layer: None,
        exercised_by: Vec::new(),
        tooling: None,
        as_layer: Default::default(),
    }
}

/// The layer a module doc declares by a trailing tag naming one of `layers`
/// (`The launch vocabulary. [domain]`), and the doc without it. A tag that
/// names no layer is left in the text: it may be a link.
fn declared_layer(doc: Option<String>, layers: &[String]) -> (Option<String>, Option<String>) {
    let Some(doc) = doc else { return (None, None) };
    let (text, tags) = crate::claim_text::split_concerns(&doc);
    match tags.as_slice() {
        [tag] if layers.contains(tag) => ((!text.is_empty()).then_some(text), Some(tag.clone())),
        _ => (Some(doc), None),
    }
}
