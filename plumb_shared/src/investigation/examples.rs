//! Starting points for the editor. The speed and height ranges are assumptions.

use super::Evidence;
use super::Investigation;
use super::Kind;
use super::Place;
use super::Scenario;
use super::Stance::Challenges;
use super::Stance::Neutral;
use super::Stance::Supports;

/// Three documented events with explicit assumptions for comparison.
pub fn examples() -> Vec<Investigation> {
	vec![concorde(), tonga(), sightline()]
}

fn concorde() -> Investigation {
	Investigation {
		title: "Concorde’s Atlantic crossing".into(),
		question: "Could a subsonic jet match Concorde’s 2 h 52 min 59 s crossing on 7 February 1996?".into(),
		origin: Place { name: "New York JFK".into(), lat: 40.6413, lon: -73.7781 },
		destination: Place { name: "London Heathrow".into(), lat: 51.47, lon: -0.4543 },
		kind: Kind::Journey,
		observed: 10_379.0,
		tolerance: 1.0,
		scenarios: vec![
			Scenario {
				name: "Concorde".into(),
				low: 1_750.0,
				high: 2_160.0,
				assumption: "Use cruise speed as the upper bound and allow for a slower climb and descent.".into(),
			},
			Scenario {
				name: "Subsonic jet".into(),
				low: 800.0,
				high: 1_350.0,
				assumption: "Give the jet a strong tailwind for much of the crossing to raise its average ground speed.".into(),
			},
		],
		evidence: vec![
			Evidence {
				source: "British Airways".into(),
				url: "https://www.britishairways.com/content/information/about-ba/history-and-heritage/celebrating-concorde".into(),
				note: "The airline gives the record time as 2 h 52 min 59 s and lists a cruise speed of 2,160 km/h. The one-second tolerance is assumed.".into(),
				group: "1996 crossing".into(),
				stances: vec![Supports, Neutral],
			},
			Evidence {
				source: "Guinness World Records · Concorde".into(),
				url: "https://www.guinnessworldrecords.com/world-records/fastest-flight-across-the-atlantic-in-a-commercial-aircraft".into(),
				note: "Guinness reports 6,035 km for the same flight. That is longer than the great-circle distance used here.".into(),
				group: "1996 crossing".into(),
				stances: vec![Supports, Neutral],
			},
			Evidence {
				source: "Guinness World Records · Subsonic".into(),
				url: "https://www.guinnessworldrecords.com/world-records/601621-fastest-subsonic-transatlantic-commercial-flight".into(),
				note: "Even with a strong tailwind, the 2020 subsonic record on this route was 4 h 56 min.".into(),
				group: "2020 crossing".into(),
				stances: vec![Neutral, Challenges],
			},
		],
	}
}

fn tonga() -> Investigation {
	Investigation {
		title: "From Tonga to Alaska".into(),
		question: "Could a pressure wave from the 15 January 2022 Hunga Tonga eruption reach Alaska in about nine hours?".into(),
		origin: Place { name: "Hunga Tonga".into(), lat: -20.55, lon: -175.38 },
		destination: Place { name: "Fairbanks, Alaska".into(), lat: 64.84, lon: -147.72 },
		kind: Kind::Sound,
		observed: 32_400.0,
		tolerance: 900.0,
		scenarios: vec![
			Scenario {
				name: "Pressure wave".into(),
				low: 290.0,
				high: 320.0,
				assumption: "Assume a slower wave through the atmosphere. The map points are representative and the timing tolerance is hypothetical.".into(),
			},
			Scenario {
				name: "Near-surface sound".into(),
				low: 330.0,
				high: 350.0,
				assumption: "Try a typical near-surface sound speed along the whole path. Timing alone cannot establish whether anyone heard a boom.".into(),
			},
		],
		evidence: vec![
			Evidence {
				source: "Alaska Climate Research Center".into(),
				url: "https://akclimate.org/tonga-eruption-shockwave/".into(),
				note: "Alaskan weather stations recorded pressure peaks 7.5 to 9.5 hours after onset. This range spans several stations.".into(),
				group: "Alaska pressure records".into(),
				stances: vec![Supports, Neutral],
			},
			Evidence {
				source: "NASA · AIRS".into(),
				url: "https://airs.jpl.nasa.gov/news/184/airs-observations-of-the-tonga-undersea-volcano-eruptions-in-january-2022/".into(),
				note: "NASA describes roughly 10,000 km to Alaska in about nine hours. Fairbanks stands in for the region here.".into(),
				group: "NASA regional estimate".into(),
				stances: vec![Supports, Challenges],
			},
		],
	}
}

fn sightline() -> Investigation {
	Investigation {
		title: "Chicago across Lake Michigan".into(),
		question: "How high would a Chicago tower need to be to clear the horizon from the dunes on 28 April 2015?".into(),
		origin: Place { name: "Grand Mere State Park".into(), lat: 42.0, lon: -86.56 },
		destination: Place { name: "Downtown Chicago".into(), lat: 41.88, lon: -87.63 },
		kind: Kind::Horizon,
		observed: 30.0,
		tolerance: 5.0,
		scenarios: vec![
			Scenario {
				name: "Skyscraper tip".into(),
				low: 360.0,
				high: 450.0,
				assumption: "Assume a camera on a dune facing a tall tower. Both heights above the lake are hypothetical and the map points are representative.".into(),
			},
			Scenario {
				name: "Lower rooftops".into(),
				low: 100.0,
				high: 250.0,
				assumption: "Try lower parts of the skyline, measuring each rooftop from lake level.".into(),
			},
		],
		evidence: vec![
			Evidence {
				source: "ABC57".into(),
				url: "https://www.abc57.com/news/mirage-of-chicago-skyline-seen-from-michigan-shoreline".into(),
				note: "ABC57 places the photo at Grand Mere. Atmospheric refraction could lift the skyline into view, an effect called looming.".into(),
				group: "28 April photograph".into(),
				stances: vec![Neutral, Neutral],
			},
			Evidence {
				source: "KFVS12".into(),
				url: "https://www.kfvs12.com/story/28942718/mirage-from-dozens-of-miles-away-shows-chicago-skyline/".into(),
				note: "The caption names Grand Mere on 28 April. The article mentions Warren Dunes, so the exact camera position remains uncertain.".into(),
				group: "28 April photograph".into(),
				stances: vec![Neutral, Neutral],
			},
		],
	}
}
