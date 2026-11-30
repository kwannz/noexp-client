use std::collections::{HashMap, HashSet};

use crate::context::tree::estimate_tokens;
use crate::models::{MessageNode, MessageRole, RagDoc};

pub const DEFAULT_RRF_K: f32 = 60.0;
pub const DEFAULT_OFFLOAD_INLINE_CHARS: usize = 2400;

/// Reciprocal Rank Fusion (RRF) across multiple ranked retrieval lists.
/// Deduplicates by `RagDoc.id`, accumulates `1.0 / (k + rank)`, sorts descending,
/// and truncates to `limit`.
pub fn rrf_fuse(lists: &[Vec<RagDoc>], k: f32, limit: usize) -> Vec<RagDoc> {
    if limit == 0 {
        return Vec::new();
    }
    let k_eff = if k.is_finite() && k > 0.0 {
        k
    } else {
        DEFAULT_RRF_K
    };

    let mut fused: HashMap<String, (RagDoc, f32)> = HashMap::new();
    for list in lists {
        let mut seen_in_list: HashSet<&str> = HashSet::new();
        for (rank_idx, doc) in list.iter().enumerate() {
            if !seen_in_list.insert(doc.id.as_str()) {
                continue;
            }
            let contribution = 1.0_f32 / (k_eff + (rank_idx as f32) + 1.0_f32);
            fused
                .entry(doc.id.clone())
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

    let mut ranked: Vec<RagDoc> = fused
        .into_values()
        .map(|(mut doc, total)| {
            doc.score = total;
            doc
        })
        .collect();

    ranked.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.id.cmp(&b.id))
    });
    ranked.truncate(limit);
    ranked
}

/// Maximal Marginal Relevance (MMR) selection under a strict token budget.
/// Balances relevance (`lambda`) against redundancy (`1.0 - lambda`) using cosine similarity
/// on `RagDoc.vec` when available, falling back to lexical Jaccard similarity.
pub fn mmr_select(candidates: &[RagDoc], lambda: f32, budget_tokens: usize) -> Vec<RagDoc> {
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
                estimate_tokens(&doc.content) as usize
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
        .map(|d| tokenize_for_similarity(&d.content))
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
                            && candidates[idx].id < candidates[prev_idx].id)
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
    a: &RagDoc,
    a_tokens: &HashSet<String>,
    b: &RagDoc,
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

/// UTF-8 char-safe head/tail offloader for oversized tool or SSH outputs.
/// Returns `(inline_text, was_offloaded)`. When offloaded, embeds a `fetch_ref("<ref_id>")`
/// pointer so the agent or user can retrieve the full raw payload on demand.
pub fn offload_large_output(ref_id: &str, raw: &str, max_inline_chars: usize) -> (String, bool) {
    let total_chars = raw.chars().count();
    if max_inline_chars == 0 || total_chars <= max_inline_chars {
        return (raw.to_string(), false);
    }

    let head_chars = ((max_inline_chars as f64) * 0.65).round() as usize;
    let head_chars = head_chars.max(1).min(total_chars);
    let tail_chars = max_inline_chars.saturating_sub(head_chars);
    let tail_chars = tail_chars.min(total_chars.saturating_sub(head_chars));
    let omitted_chars = total_chars.saturating_sub(head_chars + tail_chars);

    let head: String = raw.chars().take(head_chars).collect();
    let tail: String = if tail_chars > 0 {
        raw.chars()
            .skip(total_chars.saturating_sub(tail_chars))
            .collect()
    } else {
        String::new()
    };

    let marker = format!(
        "\n... [offloaded {omitted_chars} chars of {total_chars} total; call fetch_ref(\"{ref_id}\") to read full payload] ...\n"
    );

    let summary = if tail.is_empty() {
        format!("{head}{marker}")
    } else {
        format!("{head}{marker}{tail}")
    };

    (summary, true)
}

fn clip_chars(text: &str, max_chars: usize) -> String {
    let normalized = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let count = normalized.chars().count();
    if count <= max_chars {
        normalized
    } else {
        let clipped: String = normalized.chars().take(max_chars.saturating_sub(3)).collect();
        format!("{clipped}...")
    }
}

/// Builds a compact, deterministic 4-section structured rolling summary anchored around:
/// 1. Goal & Constraints
/// 2. Confirmed Facts
/// 3. Key State / Refs
/// 4. Open Questions
pub fn build_structured_rolling_summary(
    goal: &str,
    previous_summary: Option<&str>,
    overflow: &[MessageNode],
) -> String {
    let derived_goal = if !goal.trim().is_empty() {
        clip_chars(goal, 260)
    } else {
        overflow
            .iter()
            .find(|m| m.role == MessageRole::User && !m.content.trim().is_empty())
            .map(|m| clip_chars(&m.content, 260))
            .unwrap_or_else(|| "Ongoing Prism AI Workspace session.".to_string())
    };

    let mut confirmed_facts: Vec<String> = Vec::new();
    let mut key_refs: Vec<String> = Vec::new();
    let mut open_questions: Vec<String> = Vec::new();

    if let Some(prev) = previous_summary.map(str::trim).filter(|s| !s.is_empty()) {
        let mut section = "";
        for raw_line in prev.lines() {
            let line = raw_line.trim();
            if line.starts_with("## ") {
                section = line;
                continue;
            }
            let item = line.strip_prefix("- ").unwrap_or(line).trim();
            if item.is_empty() || item.eq_ignore_ascii_case("None recorded.") {
                continue;
            }
            match section {
                "## Confirmed Facts" if confirmed_facts.len() < 4 => {
                    confirmed_facts.push(clip_chars(item, 180));
                }
                "## Key State / Refs" if key_refs.len() < 4 => {
                    key_refs.push(clip_chars(item, 180));
                }
                "## Open Questions" if open_questions.len() < 3 => {
                    open_questions.push(clip_chars(item, 180));
                }
                _ => {}
            }
        }
    }

    for node in overflow {
        let trimmed = node.content.trim();
        if trimmed.is_empty() && node.attachments.is_empty() {
            continue;
        }

        // Capture attachment / ref / URL pointers into Key State / Refs.
        for att in &node.attachments {
            if key_refs.len() < 8 {
                key_refs.push(format!("Attachment ({}): {}", att.kind, att.name));
            }
        }
        for line in trimmed.lines() {
            let clean = line.trim();
            if (clean.contains("fetch_ref(")
                || clean.contains("ref_")
                || clean.contains("http://")
                || clean.contains("https://"))
                && key_refs.len() < 8
            {
                key_refs.push(clip_chars(clean, 160));
            }
        }

        match node.role {
            MessageRole::Assistant | MessageRole::Tool => {
                if confirmed_facts.len() < 8 && !trimmed.is_empty() {
                    let prefix = match node.model.as_deref() {
                        Some(m) => format!("[{m}] "),
                        None => String::new(),
                    };
                    confirmed_facts.push(format!("{prefix}{}", clip_chars(trimmed, 180)));
                }
            }
            MessageRole::User => {
                if (trimmed.contains('?') || trimmed.contains('？')) && open_questions.len() < 5 {
                    open_questions.push(clip_chars(trimmed, 160));
                } else if confirmed_facts.len() < 8 && !trimmed.is_empty() {
                    confirmed_facts.push(format!("[user] {}", clip_chars(trimmed, 160)));
                }
            }
            MessageRole::System => {}
        }
    }

    let format_bullets = |items: &[String]| -> String {
        if items.is_empty() {
            "- None recorded.".to_string()
        } else {
            items
                .iter()
                .map(|item| format!("- {item}"))
                .collect::<Vec<_>>()
                .join("\n")
        }
    };

    format!(
        "## Goal & Constraints\n- {derived_goal}\n\n\
## Confirmed Facts\n{}\n\n\
## Key State / Refs\n{}\n\n\
## Open Questions\n{}",
        format_bullets(&confirmed_facts),
        format_bullets(&key_refs),
        format_bullets(&open_questions),
    )
}
