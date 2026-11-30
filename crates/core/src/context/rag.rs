use std::collections::{HashMap, HashSet};

use kernel::{estimate_tokens, MemorySearchHit};

pub const DEFAULT_RRF_K: f32 = 60.0;

/// Reciprocal Rank Fusion (RRF) across multiple ranked retrieval lists.
/// Deduplicates by `MemorySearchHit.entry.id`, accumulates `1.0 / (k + rank)`, sorts descending,
/// and truncates to `limit`.
pub fn rrf_fuse(lists: &[Vec<MemorySearchHit>], k: f32, limit: usize) -> Vec<MemorySearchHit> {
    if limit == 0 {
        return Vec::new();
    }
    let k_eff = if k.is_finite() && k > 0.0 {
        k
    } else {
        DEFAULT_RRF_K
    };

    let mut fused: HashMap<String, (MemorySearchHit, f32)> = HashMap::new();
    for list in lists {
        let mut seen_in_list: HashSet<&str> = HashSet::new();
        for (rank_idx, doc) in list.iter().enumerate() {
            if !seen_in_list.insert(doc.entry.id.as_str()) {
                continue;
            }
            let contribution = 1.0_f32 / (k_eff + (rank_idx as f32) + 1.0_f32);
            fused
                .entry(doc.entry.id.clone())
                .and_modify(|(existing, total)| {
                    *total += contribution;
                    if existing.vec.is_empty() && !doc.vec.is_empty() {
                        existing.vec = doc.vec.clone();
                    }
                    if existing.tokens == 0 && doc.tokens > 0 {
                        existing.tokens = doc.tokens;
                    }
                })
                .or_insert_with(|| (doc.clone(), contribution));
        }
    }

    let mut ranked: Vec<MemorySearchHit> = fused
        .into_values()
        .map(|(mut doc, total)| {
            doc.score = total;
            doc
        })
        .collect();

    ranked.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.entry.id.cmp(&b.entry.id))
    });
    ranked.truncate(limit);
    ranked
}

/// Maximal Marginal Relevance (MMR) selection under a strict token budget.
/// Balances relevance (`lambda`) against redundancy (`1.0 - lambda`) using cosine similarity
/// on `MemorySearchHit.vec` when available, falling back to lexical Jaccard similarity.
pub fn mmr_select(
    candidates: &[MemorySearchHit],
    lambda: f32,
    budget_tokens: usize,
) -> Vec<MemorySearchHit> {
    if candidates.is_empty() || budget_tokens == 0 {
        return Vec::new();
    }
    let lambda_eff = if lambda.is_finite() {
        lambda.clamp(0.0, 1.0)
    } else {
        0.7
    };

    let token_costs: Vec<usize> = candidates
        .iter()
        .map(|doc| {
            if doc.tokens > 0 {
                doc.tokens
            } else {
                estimate_tokens(&doc.entry.content) as usize
            }
        })
        .collect();

    let min_score = candidates
        .iter()
        .map(|d| if d.score.is_finite() { d.score } else { 0.0 })
        .fold(f32::INFINITY, f32::min);
    let max_score = candidates
        .iter()
        .map(|d| if d.score.is_finite() { d.score } else { 0.0 })
        .fold(f32::NEG_INFINITY, f32::max);
    let score_span = (max_score - min_score).max(0.0);

    let normalized_scores: Vec<f32> = candidates
        .iter()
        .map(|d| {
            let s = if d.score.is_finite() { d.score } else { 0.0 };
            if score_span > 1e-6 {
                (s - min_score) / score_span
            } else {
                1.0
            }
        })
        .collect();

    let token_sets: Vec<HashSet<String>> = candidates
        .iter()
        .map(|d| tokenize_for_similarity(&d.entry.content))
        .collect();

    let mut remaining: Vec<usize> = (0..candidates.len()).collect();
    let mut selected_indices: Vec<usize> = Vec::new();
    let mut used_tokens: usize = 0;

    while !remaining.is_empty() {
        let mut best_pos: Option<usize> = None;
        let mut best_mmr = f32::NEG_INFINITY;

        for (pos, &idx) in remaining.iter().enumerate() {
            let cost = token_costs[idx];
            if used_tokens.saturating_add(cost) > budget_tokens {
                continue;
            }
            let rel = normalized_scores[idx];
            let max_sim = if selected_indices.is_empty() {
                0.0
            } else {
                selected_indices
                    .iter()
                    .map(|&sel_idx| {
                        doc_similarity(
                            &candidates[idx],
                            &token_sets[idx],
                            &candidates[sel_idx],
                            &token_sets[sel_idx],
                        )
                    })
                    .fold(0.0_f32, f32::max)
            };

            let mmr = lambda_eff * rel - (1.0 - lambda_eff) * max_sim;
            let is_better = match best_pos {
                None => true,
                Some(prev_pos) => {
                    let prev_idx = remaining[prev_pos];
                    mmr > best_mmr + 1e-7
                        || ((mmr - best_mmr).abs() <= 1e-7
                            && candidates[idx].entry.id < candidates[prev_idx].entry.id)
                }
            };
            if is_better {
                best_mmr = mmr;
                best_pos = Some(pos);
            }
        }

        let Some(chosen_pos) = best_pos else {
            break;
        };
        let chosen_idx = remaining.remove(chosen_pos);
        used_tokens = used_tokens.saturating_add(token_costs[chosen_idx]);
        selected_indices.push(chosen_idx);
    }

    selected_indices
        .into_iter()
        .map(|idx| candidates[idx].clone())
        .collect()
}

fn doc_similarity(
    a: &MemorySearchHit,
    a_tokens: &HashSet<String>,
    b: &MemorySearchHit,
    b_tokens: &HashSet<String>,
) -> f32 {
    if !a.vec.is_empty() && a.vec.len() == b.vec.len() {
        return cosine_similarity(&a.vec, &b.vec);
    }
    jaccard_similarity(a_tokens, b_tokens)
}

fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    let mut dot = 0.0_f32;
    let mut norm_a = 0.0_f32;
    let mut norm_b = 0.0_f32;
    for (&x, &y) in a.iter().zip(b.iter()) {
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    let denom = norm_a.sqrt() * norm_b.sqrt();
    if denom <= 1e-8 || !denom.is_finite() {
        0.0
    } else {
        (dot / denom).clamp(0.0, 1.0)
    }
}

fn tokenize_for_similarity(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .map(str::to_lowercase)
        .collect()
}

fn jaccard_similarity(a: &HashSet<String>, b: &HashSet<String>) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let intersection = a.intersection(b).count() as f32;
    let union = a.union(b).count() as f32;
    if union <= 0.0 {
        0.0
    } else {
        (intersection / union).clamp(0.0, 1.0)
    }
}

