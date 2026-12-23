//! Phishing-link heuristics (pure, Discord-independent).
//!
//! Inspects message text for suspicious URLs: bare-IP hosts, typosquats of
//! known brands, brand misuse as a subdomain of an unrelated domain, punycode
//! homoglyphs, and URL shorteners. The heuristics are deliberately
//! conservative — only high-confidence findings are treated as threats.

/// Classification of a suspicious URL finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhishKind {
    /// Host is a bare IP address (v4 or v6).
    IpHost,
    /// Host is a close misspelling of a known brand (typosquatting).
    Typosquat,
    /// A known brand appears as a subdomain of an unrelated domain,
    /// e.g. `discord.com.evil.example`.
    BrandMisuse,
    /// Punycode host that decodes close to a brand label (homoglyph attack).
    Homoglyph,
    /// URL shortener service: flagged for review, never auto-deleted.
    Shortener,
}

impl PhishKind {
    /// True when the finding is confident enough to act on (delete + log).
    #[must_use]
    pub fn is_threat(&self) -> bool {
        !matches!(self, Self::Shortener)
    }

    /// Human-readable label used in bot alerts and audit logs.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::IpHost => "ip-host",
            Self::Typosquat => "typosquat",
            Self::BrandMisuse => "brand-misuse",
            Self::Homoglyph => "homoglyph",
            Self::Shortener => "shortener",
        }
    }
}

/// One finding from inspecting message text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// The normalized lowercase host that triggered the finding.
    pub host: String,
    /// What kind of suspicion it is.
    pub kind: PhishKind,
}

/// Well-known brands whose look-alikes are flagged.
const BRANDS: &[&str] = &[
    "discord.com",
    "discord.gg",
    "discordapp.com",
    "discordapp.net",
    "discord.media",
    "steamcommunity.com",
    "steampowered.com",
    "google.com",
    "gmail.com",
    "github.com",
    "gitlab.com",
    "microsoft.com",
    "apple.com",
    "paypal.com",
    "amazon.com",
    "netflix.com",
    "roblox.com",
    "epicgames.com",
    "steam-chat.com",
];

/// URL shortener services (flagged, not deleted).
const SHORTENERS: &[&str] = &[
    "bit.ly",
    "tinyurl.com",
    "t.co",
    "goo.gl",
    "ow.ly",
    "is.gd",
    "buff.ly",
    "rebrand.ly",
    "cutt.ly",
    "rb.gy",
    "shorturl.at",
    "t.ly",
];

/// Extracts lowercase hosts from all `scheme://` URLs in the text.
fn hosts_in(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = content;
    while let Some(pos) = rest.find("://") {
        let after = &rest[pos + 3..];
        let host: String = after
            .chars()
            .take_while(|c| !matches!(c, '/' | '?' | '#' | ' ' | '\n' | '\r' | '\t'))
            .collect();
        let host = host.split('@').next_back().unwrap_or_default();
        // Bracketed IPv6 hosts keep their colons; strip the brackets here.
        let host = if let Some(rest) = host.strip_prefix('[') {
            rest.split(']').next().unwrap_or_default()
        } else {
            host.split(':').next().unwrap_or_default()
        };
        let host = host.to_lowercase();
        let host = host.trim_start_matches("www.");
        if !host.is_empty() {
            out.push(host.to_string());
        }
        rest = after;
    }
    out
}

/// True when the host is a bare IPv4 or IPv6 literal.
fn is_ip_host(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.contains(':') {
        return host
            .chars()
            .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.');
    }
    let mut n = 0;
    for part in host.split('.') {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
        n += 1;
    }
    n == 4
}

/// Levenshtein distance with a cheap length-difference early exit.
fn levenshtein(a: &str, b: &str) -> usize {
    let (a, b) = if a.len() < b.len() { (a, b) } else { (b, a) };
    if b.len() - a.len() > 3 {
        return usize::MAX;
    }
    let b_chars: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b_chars.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut curr = vec![i + 1];
        for (j, cb) in b_chars.iter().enumerate() {
            let cost = usize::from(ca != *cb);
            curr.push((prev[j] + cost).min(curr[j] + 1).min(prev[j + 1] + 1));
        }
        prev = curr;
    }
    prev[b_chars.len()]
}

/// Strips the punycode `xn--` prefix and the trailing encoded suffix from a
/// label, leaving the plain-ASCII core for comparison against brands.
fn punycode_core(label: &str) -> &str {
    let Some(core) = label.strip_prefix("xn--") else {
        return label;
    };
    match core.rfind('-') {
        // Trailing `-<1..6 chars>` is the punycode delimiter.
        Some(idx) if core.len() - idx <= 7 => &core[..idx],
        _ => core,
    }
}

/// Inspects a single normalized host and returns the first finding, if any.
#[must_use]
pub fn inspect_host(host: &str) -> Option<Finding> {
    let host = host.trim().trim_start_matches("www.").to_lowercase();
    if host.is_empty() {
        return None;
    }
    if is_ip_host(&host) {
        return Some(Finding {
            host,
            kind: PhishKind::IpHost,
        });
    }
    if SHORTENERS.contains(&host.as_str()) {
        return Some(Finding {
            host,
            kind: PhishKind::Shortener,
        });
    }
    for brand in BRANDS {
        let brand = *brand; // &'static str
        if host == brand {
            continue; // known-good brand, not suspicious by itself
        }
        // Brand used as a label within an unrelated host, e.g.
        // `discord.com.evil.example` — the brand is a prefix of the host.
        if host.starts_with(&format!("{brand}.")) {
            return Some(Finding {
                host,
                kind: PhishKind::BrandMisuse,
            });
        }
        // Typosquat: close to the full host name.
        if levenshtein(&host, brand) <= 2 {
            return Some(Finding {
                host,
                kind: PhishKind::Typosquat,
            });
        }
        // Homoglyph: punycode label close to a brand's first label.
        if host.starts_with("xn--") {
            let brand_label = brand.split('.').next().unwrap_or(brand);
            // Compare the host's first label against the brand's first label.
            let host_label = host.split('.').next().unwrap_or(&host);
            if levenshtein(punycode_core(host_label), brand_label) <= 2 {
                return Some(Finding {
                    host,
                    kind: PhishKind::Homoglyph,
                });
            }
        }
    }
    None
}

/// Inspects message text and returns one finding per suspicious host.
///
/// Hosts are deduplicated, preserving first-seen order.
#[must_use]
pub fn inspect_text(content: &str) -> Vec<Finding> {
    let mut seen: Vec<String> = Vec::new();
    let mut findings = Vec::new();
    for host in hosts_in(content) {
        if seen.contains(&host) {
            continue;
        }
        seen.push(host.clone());
        if let Some(finding) = inspect_host(&host) {
            findings.push(finding);
        }
    }
    findings
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_message_has_no_findings() {
        assert!(
            inspect_text("visit https://discord.gg/invite and https://discord.com/app").is_empty()
        );
        assert!(inspect_text("no links here at all").is_empty());
    }

    #[test]
    fn typosquat_is_detected() {
        let findings = inspect_text("claim here: http://discird.com/free");
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].host, "discird.com");
        assert_eq!(findings[0].kind, PhishKind::Typosquat);
        assert!(findings[0].kind.is_threat());
    }

    #[test]
    fn brand_as_subdomain_is_misuse() {
        let findings = inspect_text("look: https://discord.com.evil.example/x");
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, PhishKind::BrandMisuse);
    }

    #[test]
    fn ip_host_is_flagged() {
        let findings = inspect_text("http://192.168.1.10/login and http://[::1]/x");
        assert_eq!(findings.len(), 2);
        assert!(findings.iter().all(|f| f.kind == PhishKind::IpHost));
    }

    #[test]
    fn shortener_is_flagged_but_not_a_threat() {
        let findings = inspect_text("https://bit.ly/abc123");
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, PhishKind::Shortener);
        assert!(!findings[0].kind.is_threat());
    }

    #[test]
    fn punycode_homoglyph_is_detected() {
        // A punycode label whose ASCII core is close to the brand "discord".
        let findings = inspect_text("https://xn--discrd-2eb.com/verify");
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, PhishKind::Homoglyph);
    }

    #[test]
    fn unrelated_punycode_is_clean() {
        assert!(inspect_text("https://xn--bcher-kva.example.de/").is_empty());
    }

    #[test]
    fn hosts_are_deduplicated() {
        let findings = inspect_text("http://discird.com and http://www.discird.com/again");
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn levenshtein_basics() {
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("", "abc"), 3);
        assert_eq!(levenshtein("abc", "abc"), 0);
        // Length difference beyond the window exits early.
        assert_eq!(levenshtein("a", "abcdefgh"), usize::MAX);
    }
}
