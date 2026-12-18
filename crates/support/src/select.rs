//! Choosing the supports: the cheapest set of candidates that reaches every
//! demand (weighted set cover). Greedy by cost per newly reached demand, then
//! supports that others make redundant are dropped, most expensive first, and
//! a support is swapped for a cheaper one that alone reaches what only it
//! reached. Ties go to the lower candidate id, so the result is deterministic.

use serde::Serialize;

use crate::candidates::Plan;

#[derive(Clone, Debug, Serialize)]
pub struct Choice {
    pub candidate: u32,
    /// Demands this support reaches.
    pub covers: Vec<u32>,
    /// Demands no other chosen support reaches.
    pub sole: Vec<u32>,
    /// The cheapest candidates that reach the same sole demands, with their cost.
    pub alternatives: Vec<(u32, f32)>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Selection {
    pub chosen: Vec<Choice>,
    /// Demands no feasible candidate reaches.
    pub unreached: Vec<u32>,
    pub total_cost: f32,
}

/// `excluded` candidates are never chosen (e.g. ones routing failed for).
pub(crate) fn select(plan: &Plan, excluded: &[bool]) -> Selection {
    let n = plan.demands.len();
    let usable = |c: usize| !excluded.get(c).copied().unwrap_or(false) && plan.candidates[c].infeasible.is_none();
    let cost = |c: usize| plan.candidates[c].cost.total.max(1e-6);
    // Which candidates reach each demand.
    let mut reached_by: Vec<Vec<u32>> = vec![Vec::new(); n];
    for (c, ds) in plan.covers.iter().enumerate() {
        if usable(c) {
            for &d in ds {
                reached_by[d as usize].push(c as u32);
            }
        }
    }
    let unreached: Vec<u32> = (0..n as u32).filter(|&d| reached_by[d as usize].is_empty()).collect();

    // Greedy: lowest cost per demand it newly reaches.
    let mut covered = vec![false; n];
    for &d in &unreached {
        covered[d as usize] = true; // nothing can, so do not chase them
    }
    let mut chosen: Vec<u32> = Vec::new();
    let mut gain: Vec<usize> =
        plan.covers.iter().enumerate().map(|(c, ds)| if usable(c) { ds.len() } else { 0 }).collect();
    loop {
        let best = (0..plan.candidates.len())
            .filter(|&c| gain[c] > 0)
            .min_by(|&a, &b| (cost(a) / gain[a] as f32).total_cmp(&(cost(b) / gain[b] as f32)).then(a.cmp(&b)));
        let Some(c) = best else { break };
        chosen.push(c as u32);
        for &d in &plan.covers[c] {
            if !covered[d as usize] {
                covered[d as usize] = true;
                for &other in &reached_by[d as usize] {
                    gain[other as usize] -= 1;
                }
            }
        }
    }

    // How many chosen supports reach each demand.
    let mut count = vec![0u32; n];
    for &c in &chosen {
        for &d in &plan.covers[c as usize] {
            count[d as usize] += 1;
        }
    }
    // Drop supports whose every demand another one reaches, most expensive first.
    let mut order = chosen.clone();
    order.sort_by(|&a, &b| cost(b as usize).total_cmp(&cost(a as usize)).then(a.cmp(&b)));
    for c in order {
        if plan.covers[c as usize].iter().all(|&d| count[d as usize] > 1) {
            for &d in &plan.covers[c as usize] {
                count[d as usize] -= 1;
            }
            chosen.retain(|&x| x != c);
        }
    }
    // Swap a support for a cheaper one reaching all it alone reaches.
    for _ in 0..4 {
        let mut changed = false;
        for i in 0..chosen.len() {
            let c = chosen[i] as usize;
            let sole: Vec<u32> = plan.covers[c].iter().copied().filter(|&d| count[d as usize] == 1).collect();
            let Some(&first) = sole.first() else { continue };
            let better = reached_by[first as usize]
                .iter()
                .map(|&o| o as usize)
                .filter(|&o| o != c && cost(o) < cost(c) - 1e-6 && !chosen.contains(&(o as u32)))
                .filter(|&o| sole.iter().all(|d| plan.covers[o].binary_search(d).is_ok()))
                .min_by(|&a, &b| cost(a).total_cmp(&cost(b)).then(a.cmp(&b)));
            if let Some(o) = better {
                for &d in &plan.covers[c] {
                    count[d as usize] -= 1;
                }
                for &d in &plan.covers[o] {
                    count[d as usize] += 1;
                }
                chosen[i] = o as u32;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    chosen.sort_unstable();

    let choices: Vec<Choice> = chosen
        .iter()
        .map(|&c| {
            let covers = plan.covers[c as usize].clone();
            let sole: Vec<u32> = covers.iter().copied().filter(|&d| count[d as usize] == 1).collect();
            let mut alternatives: Vec<(u32, f32)> = match sole.first() {
                Some(&d) => reached_by[d as usize]
                    .iter()
                    .copied()
                    .filter(|&o| o != c && sole.iter().all(|s| plan.covers[o as usize].binary_search(s).is_ok()))
                    .map(|o| (o, cost(o as usize)))
                    .collect(),
                None => Vec::new(),
            };
            alternatives.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
            alternatives.truncate(3);
            Choice { candidate: c, covers, sole, alternatives }
        })
        .collect();
    let total_cost = chosen.iter().map(|&c| cost(c as usize)).sum();
    Selection { chosen: choices, unreached, total_cost }
}
