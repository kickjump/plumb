use url::Url;

use super::Investigation;
use super::Kind;
use crate::validation::InvalidField;
use crate::validation::Result;
use crate::validation::number;
use crate::validation::text;
use crate::validation::web_url;

// Generous bounds for Earth-scale observations. The lower bound on divisors
// keeps every predicted interval and required speed finite.
const MAX_VALUE: f64 = 1e9;

pub(super) fn validate(case: &Investigation) -> Result {
	text("title", &case.title, 160)?;
	text("question", &case.question, 1000)?;
	for (field, place) in [("origin", &case.origin), ("destination", &case.destination)] {
		text(&format!("{field}.name"), &place.name, 120)?;
		number(&format!("{field}.lat"), place.lat, -90.0, 90.0)?;
		number(&format!("{field}.lon"), place.lon, -180.0, 180.0)?;
	}

	let minimum = if case.kind == Kind::Horizon {
		0.0
	} else {
		1e-9
	};
	number("observed", case.observed, minimum, MAX_VALUE)?;
	number("tolerance", case.tolerance, 0.0, MAX_VALUE)?;

	if !(1..=6).contains(&case.scenarios.len()) {
		return Err(InvalidField::new("scenarios", "expected 1 to 6 scenarios"));
	}
	for (index, scenario) in case.scenarios.iter().enumerate() {
		let path = format!("scenarios[{index}]");
		text(&format!("{path}.name"), &scenario.name, 120)?;
		text(&format!("{path}.assumption"), &scenario.assumption, 1000)?;
		number(&format!("{path}.low"), scenario.low, minimum, MAX_VALUE)?;
		number(
			&format!("{path}.high"),
			scenario.high,
			scenario.low,
			MAX_VALUE,
		)?;
	}

	if case.evidence.len() > 32 {
		return Err(InvalidField::new("evidence", "expected at most 32 sources"));
	}
	for (index, source) in case.evidence.iter().enumerate() {
		let path = format!("evidence[{index}]");
		text(&format!("{path}.source"), &source.source, 160)?;
		text(&format!("{path}.note"), &source.note, 2000)?;
		text(&format!("{path}.group"), &source.group, 120)?;
		if !source.url.is_empty() {
			public_link(&format!("{path}.url"), &source.url)?;
		}
		if source.stances.len() != case.scenarios.len() {
			return Err(InvalidField::new(
				format!("{path}.stances"),
				"expected one stance per scenario",
			));
		}
	}
	Ok(())
}

// Citations are links only. Require a qualified DNS name and exclude IP
// literals and local suffixes. No DNS resolution or network fetch occurs.
fn public_link(field: &str, value: &str) -> Result {
	web_url(field, value)?;
	let invalid = || InvalidField::new(field, "expected a public HTTPS link");
	let url = Url::parse(value).map_err(|_| invalid())?;
	let host = url.domain().ok_or_else(invalid)?;
	let authority = value
		.strip_prefix("https://")
		.ok_or_else(invalid)?
		.split(['/', '?', '#'])
		.next()
		.unwrap_or_default();
	if authority.is_empty()
		|| authority.contains('@')
		|| host.len() > 253
		|| !host.contains('.')
		|| host.split('.').any(|label| {
			label.is_empty()
				|| label.len() > 63
				|| label.starts_with('-')
				|| label.ends_with('-')
				|| !label
					.bytes()
					.all(|b| b.is_ascii_alphanumeric() || b == b'-')
		})
		|| matches!(
			host.rsplit('.').next(),
			Some(
				"localhost"
					| "local"
					| "internal"
					| "home"
					| "lan"
					| "arpa"
					| "invalid"
					| "test"
					| "onion"
					| "example"
			)
		) {
		return Err(invalid());
	}
	Ok(())
}
