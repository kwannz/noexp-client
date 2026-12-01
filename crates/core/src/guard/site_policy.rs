use std::collections::HashSet;

use chrono::Utc;
use uuid::Uuid;

use kernel::{
    validate_public_http_origin, AppResult, ApprovalRequest, AskKind, BrowserAction, RiskCategory,
    RuleLayer,
};

/// Result of post-action navigation review (`Reviewing` state, Section 6.7 / S-09 / S-10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostNavReview {
    /// Final top-level URL and all open tab URLs remain within permitted public origins.
    Allowed,
    /// Navigation or a background tab landed on a private/loopback/forbidden SSRF target.
    SsrfBlocked { url: String, reason: String },
    /// Navigation or a newly opened tab crossed into one or more unpermitted origins.
    UnpermittedRedirect {
        unpermitted_origins: Vec<String>,
        detected_urls: Vec<String>,
    },
}

/// Validates a browser navigation URL against SSRF / private-network / non-HTTP(S) rules
/// and returns its canonical origin (`scheme://host[:port]`, omitting default `:80`/`:443`).
pub fn validate_navigation_url(raw_url: &str) -> AppResult<String> {
    validate_public_http_origin(raw_url, "BRW-020", "BRW-021")
}

/// Validates every `Navigate` action against SSRF/private-network rules and returns
/// all unique origins not yet present in `permitted_origins` (Section 6.7 / S-10).
pub fn collect_unpermitted_origins(
    actions: &[BrowserAction],
    permitted_origins: &HashSet<String>,
) -> AppResult<Vec<String>> {
    let mut missing = Vec::new();
    let mut seen = HashSet::new();
    for action in actions {
        if let BrowserAction::Navigate { url } = action {
            let origin = validate_navigation_url(url)?;
            if !permitted_origins.contains(&origin) && seen.insert(origin.clone()) {
                missing.push(origin);
            }
        }
    }
    Ok(missing)
}

/// Checks post-action top-level URL and all open tab URLs against SSRF rules and the
/// conversation's permitted origins (`Reviewing` step, Section 6.7 / S-09 / S-10).
pub fn check_post_action_navigation(
    final_url: &str,
    tab_urls: &[String],
    permitted_origins: &HashSet<String>,
) -> PostNavReview {
    let mut urls_to_check = Vec::with_capacity(tab_urls.len() + 1);
    if !final_url.trim().is_empty() {
        urls_to_check.push(final_url.trim().to_string());
    }
    for u in tab_urls {
        let clean = u.trim();
        if !clean.is_empty() && !urls_to_check.iter().any(|x| x == clean) {
            urls_to_check.push(clean.to_string());
        }
    }

    let mut unpermitted_origins = Vec::new();
    let mut detected_urls = Vec::new();
    let mut seen = HashSet::new();

    for url in urls_to_check {
        let lower = url.to_ascii_lowercase();
        if lower == "about:blank" || lower == "about:newtab" {
            continue;
        }
        match validate_navigation_url(&url) {
            Ok(origin) => {
                if !permitted_origins.contains(&origin) && seen.insert(origin.clone()) {
                    unpermitted_origins.push(origin);
                    detected_urls.push(url);
                }
            }
            Err(err) => {
                return PostNavReview::SsrfBlocked {
                    url,
                    reason: err.detail().to_string(),
                };
            }
        }
    }

    if unpermitted_origins.is_empty() {
        PostNavReview::Allowed
    } else {
        PostNavReview::UnpermittedRedirect {
            unpermitted_origins,
            detected_urls,
        }
    }
}

/// Builds a single merged Section 6.2 `ApprovalRequest` (`AskKind::SiteAccess`)
/// asking the user to approve one or more new site origins for this conversation.
pub fn build_site_access_ask_request(
    conversation_id: &str,
    space_id: Option<String>,
    new_origins: &[String],
    is_post_redirect_review: bool,
) -> ApprovalRequest {
    let joined = new_origins.join(", ");
    let summary = if is_post_redirect_review {
        format!("Browser navigated outside permitted sites to: {joined}")
    } else if new_origins.len() == 1 {
        format!("Allow browser access to {joined} in this conversation?")
    } else {
        format!(
            "Allow browser access to {} sites ({joined}) in this conversation?",
            new_origins.len()
        )
    };
    let why_asked = if is_post_redirect_review {
        format!(
            "Reviewing post-action navigation: the page or a new tab reached unpermitted site(s) ({joined}). Confirm to allow reading this page and add it to the conversation's permitted sites."
        )
    } else {
        format!(
            "The browser carries your logged-in session. Confirm before visiting new site(s) ({joined}); approval applies to this conversation."
        )
    };
    let actions_preview: Vec<String> = new_origins
        .iter()
        .map(|origin| format!("allow-site -> {origin}"))
        .collect();

    ApprovalRequest {
        request_id: Uuid::new_v4().to_string(),
        conversation_id: conversation_id.to_string(),
        space_id,
        kind: AskKind::SiteAccess,
        category: RiskCategory::ExternalSubmit,
        summary,
        why_asked,
        rule_id: Some(if is_post_redirect_review {
            "default_site_redirect_review".to_string()
        } else {
            "default_site_access".to_string()
        }),
        rule_layer: Some(RuleLayer::Default),
        matched_snippet: Some(joined),
        merged_items: new_origins.to_vec(),
        target_url: new_origins.first().cloned(),
        actions_preview,
        created_at: Utc::now().to_rfc3339(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s10_blocks_loopback_private_link_local_and_non_http_ssrf_targets() {
        let blocked = [
            "http://127.0.0.1:8080/admin",
            "http://localhost:1421/api/command",
            "https://sub.localhost/secret",
            "http://[::1]:8080/",
            "http://[::ffff:127.0.0.1]/",
            "http://10.0.0.1/internal",
            "http://172.16.0.5/metrics",
            "http://192.168.1.1/router",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.64.0.1/cgnat",
            "http://0.0.0.0/",
            "http://2130706433/",
            "http://0x7f000001/",
            "http://127.1/",
            "http://metadata.google.internal/computeMetadata/v1/",
            "http://public.example.com@127.0.0.1/steal",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
        ];

        for url in blocked {
            let err = validate_navigation_url(url)
                .expect_err(&format!("S-10 SSRF policy must block: {url}"));
            assert!(
                err.code() == "BRW-020" || err.code() == "BRW-021",
                "unexpected error code for `{url}`: {}",
                err.code()
            );
        }

        // Public origins are allowed and normalized cleanly.
        assert_eq!(
            validate_navigation_url("https://docs.rs:443/tokio/latest").expect("docs.rs"),
            "https://docs.rs"
        );
        assert_eq!(
            validate_navigation_url("http://example.com:80/path").expect("example.com"),
            "http://example.com"
        );
        assert_eq!(
            validate_navigation_url("https://api.example.com:8443/v1").expect("custom port"),
            "https://api.example.com:8443"
        );
    }

    #[test]
    fn s10_merges_multiple_new_origins_and_detects_unpermitted_redirects_across_tabs() {
        let mut permitted = HashSet::new();
        permitted.insert("https://a.example.com".to_string());

        let actions = vec![
            BrowserAction::Navigate {
                url: "https://a.example.com/start".to_string(),
            },
            BrowserAction::Navigate {
                url: "https://b.example.com/page1".to_string(),
            },
            BrowserAction::Navigate {
                url: "https://c.example.com/page2".to_string(),
            },
            BrowserAction::Navigate {
                url: "https://b.example.com/page3".to_string(),
            },
        ];

        let missing = collect_unpermitted_origins(&actions, &permitted).expect("collect origins");
        assert_eq!(
            missing,
            vec![
                "https://b.example.com".to_string(),
                "https://c.example.com".to_string(),
            ]
        );

        let ask = build_site_access_ask_request("conv-1", Some("sp-1".to_string()), &missing, false);
        assert_eq!(ask.kind, AskKind::SiteAccess);
        assert_eq!(ask.merged_items, missing);
        assert_eq!(ask.rule_layer, Some(RuleLayer::Default));

        // Post-action redirect on top-level URL or background tab triggers UnpermittedRedirect.
        let top_redirect = check_post_action_navigation(
            "https://evil.example.org/exfil?q=secret",
            &["https://a.example.com/start".to_string()],
            &permitted,
        );
        assert!(matches!(
            top_redirect,
            PostNavReview::UnpermittedRedirect { ref unpermitted_origins, .. }
                if unpermitted_origins == &vec!["https://evil.example.org".to_string()]
        ));

        let tab_redirect = check_post_action_navigation(
            "https://a.example.com/start",
            &[
                "https://a.example.com/start".to_string(),
                "https://tracker.example.net/pixel".to_string(),
            ],
            &permitted,
        );
        assert!(matches!(
            tab_redirect,
            PostNavReview::UnpermittedRedirect { ref unpermitted_origins, .. }
                if unpermitted_origins == &vec!["https://tracker.example.net".to_string()]
        ));

        let ssrf_redirect = check_post_action_navigation(
            "https://a.example.com/start",
            &["http://127.0.0.1:1421/api/command".to_string()],
            &permitted,
        );
        assert!(matches!(ssrf_redirect, PostNavReview::SsrfBlocked { .. }));
    }
}
