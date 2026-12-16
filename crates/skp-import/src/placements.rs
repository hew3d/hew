//! The file's placement graph, read and composed in Hew.
//!
//! [`skpwright::Model::scene`] builds one node per placement path and
//! stops only at a fixed depth. A definition that places itself therefore
//! expands exponentially, and a file nested past that depth loses what
//! lies below it. Hew reads the placement lists itself instead:
//!
//! - one walk over the definitions counts the placements the way the
//!   kernel counts them, and finds every placement of a definition already
//!   above it on its own path: those are left out and counted. The walk is
//!   linear in the file whatever the paths multiply to, except inside a
//!   cycle (a damaged file), where what a definition holds depends on the
//!   path above it, so the cycle is expanded path by path, within a budget
//!   that ends in `too_large`;
//! - the composed tree is then built without a depth cap, iteratively,
//!   and only for a file that passed the count.

use std::collections::{BTreeMap, BTreeSet};

use kernel::MAX_EXPANDED_PLACEMENTS;
use skpwright::{GeometryRun, Model, Node};

/// The most nodes the composed tree may hold: a memory bound, beside the
/// kernel's count (which pure containers do not enter).
const MAX_NODES: usize = 4 * MAX_EXPANDED_PLACEMENTS;

const IDENTITY: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

pub(crate) struct Shape {
    /// The file holds more than a document can: more than
    /// [`MAX_EXPANDED_PLACEMENTS`] placements by the kernel's count, or a
    /// composed tree past the memory bound.
    pub too_large: bool,
    /// The name of a definition that places itself, directly or through
    /// others.
    pub places_itself: Option<String>,
    /// How many placements of a definition already above them were left
    /// out.
    pub left_out: usize,
    /// A cycle outgrew the work budget of the path-by-path walk, and the
    /// repeats were left out as discovery met them (see `fallback_dropped`).
    pub budget_exceeded: bool,
    /// Then: (run, index in its `placed` list) of every placement left out.
    fallback_dropped: Option<BTreeSet<(usize, usize)>>,
    /// Definition map index -> its run (the first naming it).
    run_of: BTreeMap<u32, usize>,
}

/// A run that holds a face stands for one Object; a pure container for
/// none.
fn carries_geometry(run: &GeometryRun) -> bool {
    !run.mesh.faces.is_empty()
}

/// The top-level instances' placements, as `Model::scene` picks them.
fn top_level(model: &Model) -> impl Iterator<Item = &skpwright::Instance> {
    // The runs by start, with the furthest end reached up to each: an
    // offset is inside some run when the last run starting at or before
    // it reaches past it. One lookup per instance rather than a scan of
    // every run.
    let mut spans: Vec<(usize, usize)> = model.geometry.iter().map(|r| (r.start, r.end)).collect();
    spans.sort_unstable();
    let mut reach = 0;
    let spans: Vec<(usize, usize)> = spans
        .into_iter()
        .map(|(start, end)| {
            reach = reach.max(end);
            (start, reach)
        })
        .collect();
    model.instances.iter().filter(move |i| {
        let at = spans.partition_point(|&(start, _)| start <= i.offset);
        !(at > 0 && i.offset < spans[at - 1].1)
    })
}

/// The 13-f64 transform as a row-major 4x4 in metres, as skpwright reads
/// it, with the weight (`t[12]`) applied: a placement of weight `w` is
/// scaled by `1 / w`. A weight that is not a number or is zero is read as
/// 1.
fn mat_of(t: &[f64; 13]) -> [f64; 16] {
    const M_PER_IN: f64 = 0.0254;
    let mut m = [
        t[0],
        t[1],
        t[2],
        t[9] * M_PER_IN,
        t[3],
        t[4],
        t[5],
        t[10] * M_PER_IN,
        t[6],
        t[7],
        t[8],
        t[11] * M_PER_IN,
        0.0,
        0.0,
        0.0,
        1.0,
    ];
    let w = t[12];
    if w.is_finite() && w != 0.0 && w != 1.0 {
        for v in &mut m[..12] {
            *v /= w;
        }
    }
    m
}

fn mat_mul(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut out = [0.0f64; 16];
    for r in 0..4 {
        for c in 0..4 {
            out[r * 4 + c] = (0..4).map(|k| a[r * 4 + k] * b[k * 4 + c]).sum();
        }
    }
    out
}

impl Shape {
    pub(crate) fn of(model: &Model) -> Shape {
        let mut run_of = BTreeMap::new();
        for (ri, run) in model.geometry.iter().enumerate() {
            if let Some(di) = run.def_index {
                run_of.entry(di as u32).or_insert(ri);
            }
        }
        let roots: Vec<Option<usize>> = top_level(model)
            .map(|i| run_of.get(&i.defref).copied())
            .collect();

        // The runs that place a run, directly or through others, that
        // places them in turn: what a run holds under a path depends on
        // which of its own cycle is above it only there. `scc` numbers the
        // strongly connected sets (Tarjan, iterative); `cyclic` marks a set
        // of more than one run, or a run placing itself.
        let n = model.geometry.len();
        let kids: Vec<Vec<usize>> = model
            .geometry
            .iter()
            .map(|r| {
                r.placed
                    .iter()
                    .filter_map(|p| run_of.get(&p.defref).copied())
                    .collect()
            })
            .collect();
        let mut scc = vec![usize::MAX; n];
        let mut cyclic = vec![false; n];
        {
            const NONE: usize = usize::MAX;
            let mut index = vec![NONE; n];
            let mut low = vec![0usize; n];
            let mut on_stack = vec![false; n];
            let mut members: Vec<usize> = Vec::new();
            let mut next_index = 0usize;
            let mut next_scc = 0usize;
            for start in 0..n {
                if index[start] != NONE {
                    continue;
                }
                let mut call: Vec<(usize, usize)> = vec![(start, 0)];
                index[start] = next_index;
                low[start] = next_index;
                next_index += 1;
                members.push(start);
                on_stack[start] = true;
                while let Some(&mut (v, ref mut at)) = call.last_mut() {
                    if let Some(&w) = kids[v].get(*at) {
                        *at += 1;
                        if index[w] == NONE {
                            index[w] = next_index;
                            low[w] = next_index;
                            next_index += 1;
                            members.push(w);
                            on_stack[w] = true;
                            call.push((w, 0));
                        } else if on_stack[w] {
                            low[v] = low[v].min(index[w]);
                        }
                    } else {
                        call.pop();
                        if let Some(&(parent, _)) = call.last() {
                            low[parent] = low[parent].min(low[v]);
                        }
                        if low[v] == index[v] {
                            let mut set = Vec::new();
                            while let Some(w) = members.pop() {
                                on_stack[w] = false;
                                scc[w] = next_scc;
                                set.push(w);
                                if w == v {
                                    break;
                                }
                            }
                            let loops = set.len() > 1 || kids[v].contains(&v);
                            for w in set {
                                cyclic[w] = loops;
                            }
                            next_scc += 1;
                        }
                    }
                }
            }
        }

        // One depth-first walk over the definitions. A placement of a
        // definition still being walked (above it on its path) is the
        // repeat. A run's count is memoized when it cannot depend on the
        // path above it: when it is no part of a cycle, or is entered from
        // outside its own. Inside a cycle the path is walked again for each
        // way in, so that work is budgeted: past it the file is too large.
        const SAT: usize = MAX_NODES + 1;
        #[derive(Clone, Copy, PartialEq)]
        enum State {
            New,
            Done,
        }
        struct Frame {
            ri: usize,
            next: usize,
            objects: usize,
            nodes: usize,
            memo: bool,
        }
        let frame = |ri: usize, memo: bool| Frame {
            ri,
            next: 0,
            objects: usize::from(carries_geometry(&model.geometry[ri])),
            nodes: 1,
            memo,
        };
        // A cycle whose path-by-path expansion outgrows its budget is
        // walked again the cheap way: every run memoized, a placement of a
        // run still open dropped, as discovery meets it. Never a refusal.
        let mut fallback = false;
        let (objects, nodes, dropped, first_dropped) = loop {
            let mut state = vec![State::New; n];
            let mut on_path = vec![false; n];
            let mut objects = vec![0usize; n];
            let mut nodes = vec![0usize; n];
            let mut dropped: BTreeSet<(usize, usize)> = BTreeSet::new();
            let mut first_dropped: Option<usize> = None;
            let mut work = 0usize;
            let mut blown = false;
            'roots: for &root in roots.iter().flatten() {
                if state[root] != State::New {
                    continue;
                }
                on_path[root] = true;
                let mut stack = vec![frame(root, true)];
                while let Some(top) = stack.last_mut() {
                    let placed = &model.geometry[top.ri].placed;
                    if top.next < placed.len() {
                        let pi = top.next;
                        top.next += 1;
                        if !top.memo {
                            work += 1;
                            if work > SAT {
                                blown = true;
                                break 'roots;
                            }
                        }
                        match run_of.get(&placed[pi].defref).copied() {
                            // A placement of a definition with no run: a node
                            // that holds nothing.
                            None => top.nodes = (top.nodes + 1).min(SAT),
                            Some(k) if on_path[k] => {
                                dropped.insert((top.ri, pi));
                                first_dropped.get_or_insert(k);
                                top.nodes = (top.nodes + 1).min(SAT);
                            }
                            Some(k) if state[k] == State::Done => {
                                top.objects = top.objects.saturating_add(objects[k]).min(SAT);
                                top.nodes = top.nodes.saturating_add(nodes[k]).min(SAT);
                            }
                            Some(k) => {
                                let memo = fallback || !cyclic[k] || scc[k] != scc[top.ri];
                                on_path[k] = true;
                                stack.push(frame(k, memo));
                            }
                        }
                    } else {
                        let done = stack.pop().expect("a frame");
                        on_path[done.ri] = false;
                        if done.memo {
                            state[done.ri] = State::Done;
                            objects[done.ri] = done.objects;
                            nodes[done.ri] = done.nodes;
                        }
                        if let Some(parent) = stack.last_mut() {
                            parent.objects = parent.objects.saturating_add(done.objects).min(SAT);
                            parent.nodes = parent.nodes.saturating_add(done.nodes).min(SAT);
                        }
                    }
                }
            }
            if !blown || fallback {
                break (objects, nodes, dropped, first_dropped);
            }
            fallback = true;
        };
        let mut total_objects = 0usize;
        let mut total_nodes = 0usize;
        for root in &roots {
            total_nodes = total_nodes.saturating_add(1);
            if let Some(ri) = *root {
                total_objects = total_objects.saturating_add(objects[ri]);
                total_nodes = total_nodes.saturating_add(nodes[ri].saturating_sub(1));
            }
        }
        let places_itself = first_dropped.map(|k| {
            let di = model.geometry[k].def_index;
            model
                .definition_links
                .iter()
                .find(|&&(dr, _)| Some(dr as usize) == di)
                .map(|&(_, d)| model.definitions[d].name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "unnamed component".to_string())
        });
        Shape {
            too_large: total_objects > MAX_EXPANDED_PLACEMENTS || total_nodes > MAX_NODES,
            places_itself,
            left_out: dropped.len(),
            budget_exceeded: fallback,
            fallback_dropped: fallback.then_some(dropped),
            run_of,
        }
    }

    /// The composed scene tree: the nodes `Model::scene` builds, but with
    /// no depth cap, with each placement of a definition already above it
    /// on its path left out (as a node that holds nothing, so a node's children stay
    /// in step with its run's `placed` list), and with a placement's
    /// weight applied. Only for a file whose `too_large` is false.
    pub(crate) fn scene(&self, model: &Model) -> Vec<Node> {
        let names: BTreeMap<u32, &str> = model
            .definition_links
            .iter()
            .map(|&(dr, k)| (dr, model.definitions[k].name.as_str()))
            .collect();
        #[allow(clippy::too_many_arguments)]
        let make = |defref: u32,
                    local: &[f64; 13],
                    parent: &[f64; 16],
                    material: u16,
                    hidden: bool,
                    layer: u16,
                    is_group: Option<bool>,
                    slot: Option<usize>| Node {
            definition: names.get(&defref).map(|n| (*n).to_string()),
            run: self.run_of.get(&defref).copied(),
            local: *local,
            world: mat_mul(parent, &mat_of(local)),
            material,
            hidden,
            layer,
            is_group,
            slot,
            children: Vec::new(),
        };
        struct Frame {
            node: Node,
            next: usize,
        }
        let open = |node: Node| {
            let mut node = node;
            if let Some(ri) = node.run {
                node.children.reserve_exact(model.geometry[ri].placed.len());
            }
            Frame { node, next: 0 }
        };
        let mut out = Vec::new();
        for i in top_level(model) {
            let root = make(
                i.defref,
                &i.transform,
                &IDENTITY,
                i.material.unwrap_or(0),
                i.hidden.unwrap_or(false),
                i.layer.unwrap_or(0),
                i.is_group,
                i.slot,
            );
            let mut stack = vec![open(root)];
            // How many frames of the stack stand for each run.
            let mut above: BTreeMap<usize, usize> = BTreeMap::new();
            if let Some(ri) = stack[0].node.run {
                above.insert(ri, 1);
            }
            while let Some(top) = stack.last_mut() {
                let Some(ri) = top.node.run else {
                    let done = stack.pop().expect("a frame").node;
                    match stack.last_mut() {
                        Some(parent) => parent.node.children.push(done),
                        None => out.push(done),
                    }
                    continue;
                };
                let placed = &model.geometry[ri].placed;
                if top.next < placed.len() {
                    let pi = top.next;
                    top.next += 1;
                    let p = &placed[pi];
                    let material = if p.material != 0 {
                        p.material
                    } else {
                        top.node.material
                    };
                    let mut child = make(
                        p.defref,
                        &p.transform,
                        &top.node.world,
                        material,
                        p.hidden,
                        p.layer,
                        Some(p.is_group),
                        p.slot,
                    );
                    let repeat = match &self.fallback_dropped {
                        Some(set) => set.contains(&(ri, pi)),
                        None => child.run.is_some_and(|k| above.contains_key(&k)),
                    };
                    if repeat {
                        child.run = None;
                        child.definition = None;
                    }
                    if let Some(k) = child.run {
                        *above.entry(k).or_insert(0) += 1;
                    }
                    stack.push(open(child));
                } else {
                    let done = stack.pop().expect("a frame").node;
                    if let Some(k) = done.run
                        && let Some(c) = above.get_mut(&k)
                    {
                        *c -= 1;
                        if *c == 0 {
                            above.remove(&k);
                        }
                    }
                    match stack.last_mut() {
                        Some(parent) => parent.node.children.push(done),
                        None => out.push(done),
                    }
                }
            }
        }
        out
    }
}
