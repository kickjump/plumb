//! Plumb's voice rules and forbidden-term checker.
//!
//! Plumb speaks like a calm surveyor: plain, specific, and unbothered.
//! Every finding states consistency or inconsistency under stated assumptions,
//! never certainty or accusations of fabrication.

/// Words and phrases Plumb never uses in its own voice, prompt text, or tool descriptions.
pub const FORBIDDEN_TERMS: &[&str] = &[
	"debunked",
	"debunk",
	"fake",
	"hoax",
	"false",
	"lie",
	"lies",
	"misinformation",
	"conspiracy",
	"fact-check",
	"fact check",
	"true",
	"proven",
	"prove",
	"obviously",
	"experts agree",
	"ruled out",
	"wrong",
	"you're right",
	"likely",
	"unlikely",
	"probably",
	"ai found",
];

/// Returns every forbidden term that appears as a whole word or phrase (case-insensitive)
/// in `text`.
pub fn find_forbidden_terms(text: &str) -> Vec<&'static str> {
	let lower = text.to_ascii_lowercase();
	let mut hits = Vec::new();
	for &term in FORBIDDEN_TERMS {
		if contains_whole_phrase(&lower, term) {
			hits.push(term);
		}
	}
	hits
}

fn contains_whole_phrase(haystack: &str, needle: &str) -> bool {
	let bytes = haystack.as_bytes();
	let mut start = 0;
	while let Some(offset) = haystack[start..].find(needle) {
		let begin = start + offset;
		let end = begin + needle.len();
		let before_ok = begin == 0 || !is_word_byte(bytes[begin - 1]);
		let after_ok = end == bytes.len() || !is_word_byte(bytes[end]);
		if before_ok && after_ok {
			return true;
		}
		start = begin + 1;
	}
	false
}

const fn is_word_byte(byte: u8) -> bool {
	byte.is_ascii_alphanumeric() || byte == b'_'
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn detects_whole_words_and_phrases_case_insensitively() {
		assert_eq!(find_forbidden_terms("This story is Fake."), vec!["fake"]);
		assert_eq!(
			find_forbidden_terms("Experts agree it was ruled out."),
			vec!["experts agree", "ruled out"]
		);
		assert_eq!(
			find_forbidden_terms("Holds under these assumptions."),
			Vec::<&str>::new()
		);
		// Substrings inside unrelated words must not match.
		assert_eq!(
			find_forbidden_terms("Instrument belief and retrieval."),
			Vec::<&str>::new()
		);
	}
}
