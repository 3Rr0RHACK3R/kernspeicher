//! Byte-pattern ("signature") scanning. Signatures outlive version updates
//! that move absolute addresses around; this is the thing that makes a map
//! file survive a patch instead of becoming scrap paper.

use crate::error::{KernError, Result};
use crate::types::Address;

/// One token of a parsed signature: a concrete byte, or `??` (match anything).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Exact(u8),
    Wildcard,
}

#[derive(Debug, Clone)]
pub struct Signature(pub Vec<Token>);

impl Signature {
    /// Parses "48 8B 05 ?? ?? ?? ?? 48 85 C0" into tokens.
    pub fn parse(pattern: &str) -> Result<Signature> {
        let mut tokens = Vec::new();
        for word in pattern.split_whitespace() {
            if word == "??" || word == "?" {
                tokens.push(Token::Wildcard);
            } else {
                let byte = u8::from_str_radix(word, 16)
                    .map_err(|_| KernError::BadSignature(format!("bad byte literal: {word}")))?;
                tokens.push(Token::Exact(byte));
            }
        }
        if tokens.is_empty() {
            return Err(KernError::BadSignature("empty signature".into()));
        }
        Ok(Signature(tokens))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn matches_at(&self, haystack: &[u8], pos: usize) -> bool {
        self.0.iter().enumerate().all(|(i, tok)| match tok {
            Token::Exact(b) => haystack[pos + i] == *b,
            Token::Wildcard => true,
        })
    }

    /// Finds every match of this signature inside `haystack`. Anchors on
    /// the first non-wildcard byte via `memchr` so wildcard-heavy patterns
    /// over large regions don't degrade to a byte-by-byte scan.
    pub fn find_all(&self, haystack: &[u8]) -> Vec<usize> {
        let anchor_pos = self.0.iter().position(|t| matches!(t, Token::Exact(_)));
        let Some(anchor_idx) = anchor_pos else {
            // All wildcards: every valid start position "matches". Rare
            // and useless in practice, but handled rather than panicking.
            if self.len() > haystack.len() {
                return Vec::new();
            }
            return (0..=haystack.len() - self.len()).collect();
        };
        let Token::Exact(anchor_byte) = self.0[anchor_idx] else {
            unreachable!("position() just confirmed this is Exact")
        };

        let mut matches = Vec::new();
        if haystack.len() < self.len() {
            return matches;
        }
        let search_end = haystack.len() - self.len() + anchor_idx + 1;
        if anchor_idx >= search_end {
            return matches;
        }
        let mut cursor = anchor_idx;
        while let Some(found) = memchr::memchr(anchor_byte, &haystack[cursor..search_end]) {
            let anchor_hit = cursor + found;
            let start = anchor_hit - anchor_idx;
            if self.matches_at(haystack, start) {
                matches.push(start);
            }
            cursor = anchor_hit + 1;
        }
        matches
    }

    /// Scans `haystack` (read from `base`) and requires exactly one match,
    /// which is the only safe default for "find me the real thing".
    pub fn find_unique(&self, haystack: &[u8], base: Address) -> Result<Address> {
        let hits = self.find_all(haystack);
        match hits.len() {
            0 => Err(KernError::SignatureNotFound),
            1 => base.add_size(crate::types::Size(hits[0])),
            n => Err(KernError::SignatureAmbiguous(n)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_single_wildcard_match() {
        let sig = Signature::parse("48 8B 05 ?? ?? ?? ??").unwrap();
        let mut hay = vec![0u8; 20];
        hay[5..12].copy_from_slice(&[0x48, 0x8B, 0x05, 0xAA, 0xBB, 0xCC, 0xDD]);
        let hits = sig.find_all(&hay);
        assert_eq!(hits, vec![5]);
    }

    #[test]
    fn reports_ambiguous_matches_instead_of_guessing() {
        let sig = Signature::parse("90 90").unwrap();
        let hay = vec![0x90, 0x90, 0x90, 0x90];
        // overlapping-aware: positions 0, 1, 2 all start a "90 90" pair
        assert_eq!(sig.find_all(&hay), vec![0, 1, 2]);
    }
}
