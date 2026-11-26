//! The case's evidence matrix, with a selectable explanation column.

use leptoskit::prelude::*;
use plumb_shared::case::Evidence;
use plumb_shared::case::Fit;
use plumb_shared::case::Hypothesis;

use super::controls::Divider;
use super::investigation::Body;
use super::investigation::Caption;
use super::investigation::CopyText;
use super::investigation::Inset;
use super::investigation::Section;
use super::theme::Step;
use super::theme::Tone;
use super::theme::Weight;
use super::theme::classes;
use super::theme::color;

#[derive(Clone, Debug)]
pub struct EvidenceRow {
	pub observation: Evidence,
	pub sources: String,
}

pub(crate) fn letter(index: usize) -> String {
	if index < 26 {
		((b'A' + index as u8) as char).to_string()
	} else {
		format!("{}{}", letter(index / 26 - 1), letter(index % 26))
	}
}

fn marks(row: &EvidenceRow, explanations: &[Hypothesis]) -> Vec<Fit> {
	explanations
		.iter()
		.map(|hypothesis| row.observation.fits[&hypothesis.id])
		.collect()
}

fn separates(marks: &[Fit]) -> bool {
	marks
		.first()
		.is_some_and(|first| marks.iter().any(|mark| mark != first))
}

#[component]
fn Mark(fit: Fit, active: bool, faded: bool) -> Element {
	let (glyph, words, token) = match fit {
		Fit::Fits => ("✓", "Fits", color::INK),
		Fit::DoesNotFit => ("×", "Doesn't fit", color::INK),
		Fit::SaysNothing => ("−", "Says nothing", color::INK_3),
	};
	View()
		.class(classes(&[
			"w-11 min-h-11 shrink-0 items-center justify-center",
			if active { color::SURFACE_2.bg } else { "" },
		]))
		.accessibility_label(words)
		.child(Text(glyph).aria_hidden(true).class(classes(&[
			Step::Lg.class(),
			Weight::Bold.class(),
			if faded { color::INK_3.text } else { token.text },
		])))
}

#[component]
pub fn EvidenceMatrix(
	explanations: Vec<Hypothesis>,
	rows: Vec<EvidenceRow>,
	focus: RwSignal<Option<usize>>,
) -> Element {
	if explanations.is_empty() || rows.is_empty() {
		return Body(vec![CopyText(
			"No other explanations have been compared yet.".into(),
		)]);
	}
	let selected = focus.get().filter(|index| *index < explanations.len());
	let mut table = View().child(Divider(0)).child(
		View()
			.class("flex-row items-center")
			.child(Text("Evidence").class(classes(&[
				"flex-1 px-2",
				Step::Xs.class(),
				Tone::Ink3.class(),
			])))
			.children(explanations.iter().enumerate().map(|(index, hypothesis)| {
				let label = letter(index);
				let active = selected == Some(index);
				Pressable(format!("{label}, {}", hypothesis.title))
					.class(classes(&[
						"w-11 min-h-11 shrink-0 items-center justify-center",
						if active { color::INK.bg } else { "" },
					]))
					.aria_pressed(active)
					.on_press(move || {
						focus
							.update(|current| *current = (*current != Some(index)).then_some(index))
					})
					.child(Text(label).class(classes(&[
						Weight::Bold.class(),
						if active {
							Tone::OnInk.class()
						} else {
							Tone::Ink.class()
						},
					])))
			})),
	);
	let all_marks: Vec<_> = rows.iter().map(|row| marks(row, &explanations)).collect();
	for (index, (row, marks)) in rows.iter().zip(&all_marks).enumerate() {
		let faded = !separates(marks);
		let source = [
			row.sources.as_str(),
			if faded { "doesn't tell them apart" } else { "" },
		]
		.into_iter()
		.filter(|piece| !piece.is_empty())
		.collect::<Vec<_>>()
		.join(" · ");
		table = table.child(Divider(0)).child(
			View()
				.class("flex-row")
				.test_id(format!("matrix-row-{index}"))
				.child(
					View()
						.class("flex-1 gap-1 px-2 py-2")
						.child(Text(row.observation.text.clone()).class(classes(&[
							Step::Sm.class(),
							if faded {
								Tone::Ink3.class()
							} else {
								Tone::Ink.class()
							},
						])))
						.child(Caption(source)),
				)
				.children(
					marks
						.iter()
						.enumerate()
						.map(|(column, fit)| Mark(*fit, selected == Some(column), faded)),
				),
		);
	}
	let detail = selected.map_or_else(
		|| CopyText("Tap a letter to read that explanation.".into()),
		|index| {
			let hypothesis = &explanations[index];
			let fits = all_marks
				.iter()
				.filter(|marks| marks[index] == Fit::Fits)
				.count();
			let conflicts = all_marks
				.iter()
				.filter(|marks| marks[index] == Fit::DoesNotFit)
				.count();
			Inset(vec![Section(
				format!("{} · {}", letter(index), hypothesis.title),
				vec![
					CopyText(hypothesis.description.clone()),
					Caption(format!("{fits} fit · {conflicts} against it")),
				],
			)])
		},
	);
	let mut comparison = Vec::new();
	if all_marks.iter().all(|row| !separates(row)) {
		comparison.push(CopyText(
			"None of the evidence tells these explanations apart.".into(),
		));
	} else {
		let dividing = all_marks.iter().filter(|row| separates(row)).count();
		comparison.push(CopyText(format!(
			"{dividing} of {} observations fit the explanations differently.",
			rows.len()
		)));
		for (index, hypothesis) in explanations.iter().enumerate() {
			let against = rows
				.iter()
				.zip(&all_marks)
				.filter(|(_, row)| row[index] == Fit::DoesNotFit)
				.map(|(row, _)| row.observation.text.trim_end_matches('.'))
				.collect::<Vec<_>>();
			if !against.is_empty() {
				comparison.push(CopyText(format!(
					"{} counts against {}.",
					against.join(" and "),
					hypothesis.title
				)));
			}
			for other in index + 1..explanations.len() {
				if all_marks.iter().all(|row| row[index] == row[other]) {
					comparison.push(CopyText(format!(
						"Nothing here tells {} from {}.",
						letter(index),
						letter(other)
					)));
				}
			}
		}
	}

	let explanation_count = explanations.len();
	let observation_count = rows.len();
	let explanation_noun = if explanation_count == 1 {
		"explanation"
	} else {
		"explanations"
	};
	let observation_noun = if observation_count == 1 {
		"observation"
	} else {
		"observations"
	};
	Body(vec![
		CopyText(format!(
			"{explanation_count} {explanation_noun}, compared against {observation_count} {observation_noun}. Rows that don't separate them are faded."
		)),
		View().class("flex-row flex-wrap gap-2").children(
			[
				("✓", "fits", color::INK),
				("×", "doesn't fit", color::INK),
				("−", "says nothing", color::INK_3),
			]
			.into_iter()
			.map(|(glyph, label, token)| {
				Text(format!("{glyph} {label}")).class(classes(&[Step::Xs.class(), token.text]))
			}),
		),
		View().test_id("matrix-scroll").child(table),
		detail,
		Section("What the evidence separates".into(), comparison),
	])
}

#[cfg(test)]
mod tests {
	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;
	use plumb_shared::case::CaseDocument;

	use super::*;

	#[test]
	fn the_matrix_marks_fits_and_conflicts_and_sets_aside_equal_rows() {
		let owner = crate::ui::testing::owner();
		let mut document = CaseDocument::from_json(include_str!(
			"../../../plumb_shared/tests/fixtures/harbour-sound.json"
		))
		.unwrap();
		let mut same = document.evidence[0].clone();
		same.text = "Both vessels were in the harbour.".into();
		same.fits.values_mut().for_each(|fit| *fit = Fit::Fits);
		document.evidence[0]
			.fits
			.insert("shore".into(), Fit::DoesNotFit);
		let rows: Vec<_> = [document.evidence.remove(0), same]
			.into_iter()
			.map(|observation| {
				EvidenceRow {
					observation,
					sources: "Field notes".into(),
				}
			})
			.collect();
		let focus = owner.with(|| RwSignal::new(None));
		let mut tester = WidgetTester::new(
			move || EvidenceMatrix(document.hypotheses.clone(), rows.clone(), focus),
			390.0,
			844.0,
		)
		.unwrap();
		assert!(tester.semantics().contains("doesn't tell them apart"));
		assert!(tester.get_by_text("✓").is_ok() || tester.semantics().contains("Fits"));
		assert!(tester.semantics().contains("Doesn't fit"));
		tester.tap(&Finder::label("A, Ferry signal")).unwrap();
		assert!(tester.get_by_text("The sound came from the ferry.").is_ok());
	}
}
