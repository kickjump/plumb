import {
	atlas,
	canvas,
	imagery,
	planet,
	randomSequence,
} from "./orbit-earth.js";

const RAD = Math.PI / 180;
const AMBER = "#ffc16a";
const PAPER = "#fffaf0";
const NIGHT = "#060d17";
const CYAN = "#c1ecff";
const SANS =
	'-apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Arial, sans-serif';
const clamp = (n, low = 0, high = 1) => Math.max(low, Math.min(n, high));

function point(lat, lon) {
	return [
		Math.sin(lon) * Math.cos(lat),
		Math.sin(lat),
		Math.cos(lon) * Math.cos(lat),
	];
}

function route(origin, destination, kind) {
	const a = point(origin.lat * RAD, origin.lon * RAD);
	const b = point(destination.lat * RAD, destination.lon * RAD);
	const dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
	const tangent = b.map((value, i) => value - dot * a[i]);
	const length = Math.hypot(...tangent);
	const arc = Math.atan2(length, dot);
	// Choose a stable local east tangent for exactly antipodal endpoints.
	const direction =
		length < 1e-12
			? point(0, (origin.lon + 90) * RAD)
			: tangent.map((n) => n / length);
	const at = (fraction) => {
		const c = Math.cos(fraction * arc),
			s = Math.sin(fraction * arc);
		return a.map((value, i) => value * c + direction[i] * s);
	};
	const [x, y, z] = at(0.5);
	const vertical = clamp(
		((Math.abs(origin.lat - destination.lat) * RAD) / (arc || 1) - 0.3) / 0.65,
	);
	return {
		arc,
		at,
		kind,
		lat: Math.asin(clamp(y, -1, 1)),
		lon: Math.atan2(x, z),
		vertical,
		local: kind === "horizon" || arc < 15 * RAD,
	};
}

function camera(width, height, path, lat, lon, zoom) {
	// The sound key occupies its own row, outside the projected disc.
	const field = height - (path.kind === "sound" ? 30 : 0);
	const radius =
		Math.min(width * 0.47, field * (path.local ? 0.3 : 0.48)) * zoom;
	const cx = width / 2,
		cy = field * (path.local ? 0.325 : 0.5);
	// Long routes need a wider field to keep both ends above the limb.
	const k = Math.min(
		0.55 - path.vertical * 0.46,
		Math.max(0, Math.cos(path.arc / 2 + 0.27)),
	);
	const lens = Math.sqrt(1 - k * k);
	const sin = Math.sin(lat),
		cos = Math.cos(lat);
	const east = Math.sin(lon),
		north = Math.cos(lon);
	const project = ([x, y, z]) => {
		const face = x * east + z * north;
		const depth = face * cos + y * sin;
		if (depth < k - 1e-9) return null;
		const scale = (radius * lens) / (1 - k * depth);
		return [
			cx + (x * north - z * east) * scale,
			cy - (y * cos - face * sin) * scale,
		];
	};
	return { width, height, field, cx, cy, lat, lon, radius, k, lens, project };
}

function stroke(ctx, at, from, to, color, width, steps = 90) {
	ctx.beginPath();
	let visible = false;
	for (let i = 0; i <= steps; i++) {
		const p = at(from + ((to - from) * i) / steps);
		if (p) {
			if (visible) ctx.lineTo(...p);
			else ctx.moveTo(...p);
		}
		visible = Boolean(p);
	}
	ctx.lineWidth = width;
	ctx.strokeStyle = color;
	ctx.stroke();
}

function dot(ctx, x, y, radius, color) {
	ctx.beginPath();
	ctx.arc(x, y, radius, 0, 2 * Math.PI);
	ctx.fillStyle = color;
	ctx.fill();
}

function drawEarth(ctx, view, maps, ratio, moving) {
	const { width, height, cx, cy, radius: r, project } = view;
	ctx.fillStyle = NIGHT;
	ctx.fillRect(0, 0, width, height);
	const random = randomSequence();
	for (let i = 0; i < (width * height) / 940; i++) {
		const x = random() * width,
			y = random() * height;
		ctx.globalAlpha = 0.08 + 0.42 * random();
		dot(ctx, x, y, 0.22 + 0.82 * random() ** 4, CYAN);
	}
	ctx.globalAlpha = 1;
	const glow = ctx.createRadialGradient(cx, cy, r * 0.99, cx, cy, r * 1.36);
	glow.addColorStop(0, "#aae3ff");
	glow.addColorStop(0.036, "#479eef85");
	glow.addColorStop(0.16, "#307ada36");
	glow.addColorStop(0.48, "#307ada0e");
	glow.addColorStop(1, "#307ada00");
	dot(ctx, cx, cy, r * 1.36, glow);
	// Ease the halo into the same sky behind the title and replay controls.
	const edge = ctx.createLinearGradient(0, 0, 0, view.field);
	edge.addColorStop(0, NIGHT);
	edge.addColorStop(0.055, `${NIGHT}00`);
	edge.addColorStop(0.945, `${NIGHT}00`);
	edge.addColorStop(1, NIGHT);
	ctx.fillStyle = edge;
	ctx.fillRect(0, 0, width, height);
	ctx.save();
	ctx.beginPath();
	ctx.arc(cx, cy, r, 0, 2 * Math.PI);
	ctx.clip();
	const resolution = Math.min(moving ? 340 : 1600, 2 * r * ratio);
	ctx.drawImage(planet(view, maps, resolution), cx - r, cy - r, 2 * r, 2 * r);
	const grid = "#b8e8ff23";
	for (let n = -180; n < 180; n += 15) {
		stroke(ctx, (t) => project(point(t * RAD, n * RAD)), -90, 90, grid, 0.65);
		if (Math.abs(n) < 90)
			stroke(
				ctx,
				(t) => project(point(n * RAD, t * RAD)),
				-180,
				180,
				grid,
				0.65,
				180,
			);
	}
	ctx.restore();
	const rim = ctx.createLinearGradient(
		cx - r * 0.6,
		cy + r * 0.8,
		cx + r * 0.6,
		cy - r * 0.8,
	);
	rim.addColorStop(0, "#18335f");
	rim.addColorStop(0.65, "#76bfff");
	rim.addColorStop(1, "#edffff");
	ctx.beginPath();
	ctx.arc(cx, cy, r, 0, 2 * Math.PI);
	ctx.lineWidth = 1.2;
	ctx.strokeStyle = rim;
	ctx.stroke();
}

// Convert the shared model's interval into fractions of this great circle.
// Time predictions run from the fastest to the slowest crossing. Horizon
// predictions already measure distances. Their extent is fixed while scrubbing.
function reach(report, index, investigation, progress) {
	const finding = report?.findings?.[index];
	if (!finding || !report.distance_km) return [0, 0];
	const { predicted_low: low, predicted_high: high } = finding;
	if (investigation.kind === "horizon") {
		return [low / report.distance_km, high / report.distance_km];
	}
	const elapsed = investigation.observed * progress;
	return [elapsed / high, elapsed / low];
}

function pin(ctx, p, color) {
	if (!p) return;
	const [x, y] = p;
	dot(ctx, x, y, 11, `${color}33`);
	dot(ctx, x, y, 8, NIGHT);
	dot(ctx, x, y, 6.5, color);
	dot(ctx, x, y, 5, NIGHT);
	dot(ctx, x, y, 3, color);
}

function fit(ctx, name, limit) {
	if (ctx.measureText(name).width <= limit) return name;
	const letters = Array.from(name);
	let lo = 0,
		hi = letters.length;
	while (lo + 1 < hi) {
		const mid = (lo + hi) >> 1;
		if (ctx.measureText(`${letters.slice(0, mid).join("")}…`).width <= limit)
			lo = mid;
		else hi = mid;
	}
	return `${letters.slice(0, lo).join("")}…`;
}

// Reserve space along both tracks, even before playback starts. Place tags
// first so a moving rival never dislodges a stationary place name.
function annotations(ctx, view, tracks = []) {
	const { width, field } = view;
	const small = width < 510 || field < 320;
	const margin = small ? 7 : 12;
	const occupied = [];
	for (const at of tracks) {
		for (let i = 0; i <= 32; i++) {
			const p = at(i / 32);
			if (p) occupied.push([p[0] - 12, p[1] - 12, p[0] + 12, p[1] + 12]);
		}
	}
	return (p, name, side, vertical, rival = false) => {
		if (!p) return;
		const [x, y] = p;
		if (x < 0 || x > width || y < 0 || y > field) return;
		const size = small ? 13 : 15;
		ctx.font = `600 ${size}px ${SANS}`;
		const text = fit(ctx, name, Math.min(width / 2 - margin - 19, 230));
		const w = Math.ceil(ctx.measureText(text).width) + 16;
		const h = size + (rival ? 6 : 13);
		const gap = small ? 18 : 26;
		let best;
		for (const [dx, dy] of [
			[side, vertical],
			[side, -vertical],
			[side, 0],
			[0, vertical],
			[0, -vertical],
			[-side, vertical],
			[-side, -vertical],
			[-side, 0],
			// A second row clears long names when the tracks converge.
			[0, 2 * vertical],
			[0, -2 * vertical],
			[side, 2 * vertical],
			[-side, 2 * vertical],
		]) {
			const left = Math.round(
				clamp(x - w / 2 + dx * (w / 2 + gap), margin, width - margin - w),
			);
			const top = Math.round(
				clamp(y - h / 2 + dy * (h / 2 + gap), margin, field - margin - h),
			);
			const right = left + w,
				bottom = top + h;
			let penalty = 0;
			for (const [l, t, r, b, weight = 1] of occupied) {
				penalty +=
					weight *
					Math.max(0, Math.min(right, r) - Math.max(left, l)) *
					Math.max(0, Math.min(bottom, b) - Math.max(top, t));
			}
			if (!best || best.penalty > penalty)
				best = { left, top, right, bottom, penalty };
			if (penalty === 0) break;
		}
		const { left, top, right, bottom } = best;
		// Keep text clear of text in preference to a track at crowded edges.
		occupied.push([left - 6, top - 6, right + 6, bottom + 6, 100]);
		ctx.save();
		ctx.shadowColor = "#020915d9";
		ctx.shadowBlur = 4;
		ctx.lineWidth = 1.3;
		ctx.strokeStyle = rival ? CYAN : PAPER;
		ctx.beginPath();
		ctx.moveTo(x, y);
		ctx.lineTo(clamp(x, left + 6, right - 6), clamp(y, top + 3, bottom - 3));
		ctx.stroke();
		if (!rival) {
			ctx.shadowOffsetY = 2;
			ctx.beginPath();
			ctx.roundRect(left, top, w, h, [3, 2, 3, 2]);
			ctx.fillStyle = PAPER;
			ctx.fill();
			ctx.shadowColor = "transparent";
		}
		ctx.textAlign = "center";
		ctx.textBaseline = "middle";
		if (rival) {
			ctx.strokeStyle = NIGHT;
			ctx.lineWidth = 3;
			ctx.lineJoin = "round";
			ctx.strokeText(text, left + w / 2, top + h / 2 + 0.5);
		}
		ctx.fillStyle = rival ? CYAN : "#30263c";
		ctx.fillText(text, left + w / 2, top + h / 2 + 0.5);
		ctx.restore();
	};
}

function localProfile(ctx, view, path, report, kind) {
	const { width, field, cx, project } = view;
	const center = project(path.at(0.5));
	const y = Math.min(field * 0.72, field - 62);
	const fade = ctx.createLinearGradient(0, field * 0.31, 0, field * 0.62);
	fade.addColorStop(0, `${NIGHT}00`);
	fade.addColorStop(1, NIGHT);
	ctx.fillStyle = fade;
	ctx.fillRect(0, 0, width, field);
	if (center && center[1] < y - 47) {
		ctx.setLineDash([2, 4]);
		ctx.beginPath();
		ctx.moveTo(...center);
		ctx.lineTo(cx, y - 48);
		ctx.strokeStyle = "#afdcf4a0";
		ctx.lineWidth = 1;
		ctx.stroke();
		ctx.setLineDash([]);
		pin(ctx, center, AMBER);
	}
	if (kind === "horizon") return;
	const km = report?.distance_km;
	const distance = km
		? km < 1
			? `${Math.round(km * 1000)} m`
			: `${Number(km.toPrecision(4))} km`
		: "";
	ctx.font = "500 11px ui-monospace, monospace";
	ctx.textAlign = "center";
	ctx.fillStyle = CYAN;
	ctx.fillText(`LOCAL SCALE  ${distance}`, cx, y - 32);
	return (t) => [width * (0.16 + 0.68 * t), y - 12 * Math.sin(t * Math.PI)];
}

// The solid ray is one sample (central eye height to the highest target).
// The dashed tangent uses the report's threshold at that same eye height.
// Neither is a verdict for the full range of possible heights.
function section(
	ctx,
	view,
	investigation,
	finding,
	index,
	progress,
	near,
	far,
) {
	const { width, height, cx } = view;
	const { low, high } = investigation.scenarios[index];
	const { threshold } = finding;
	const { observed } = investigation;
	const small = width < 510 || height < 320;
	const baseline = Math.min(height * 0.76, height - (small ? 78 : 98));
	const scale = (baseline * 0.34) / Math.max(high, threshold, observed, 1);
	const eye = observed * scale,
		minimum = threshold * scale;
	const rise = (Math.sqrt(eye) + Math.sqrt(minimum)) ** 2;
	const x = (t) => width * (0.18 + 0.64 * t);
	const ground = (t) => [x(t), baseline - rise * t * (1 - t)];
	const ray = (h, t) => [x(t), baseline - eye * (1 - t) - h * scale * t];
	const color = ctx.createLinearGradient(
		0,
		baseline - rise / 4,
		0,
		baseline + 52,
	);
	color.addColorStop(0, "#3275a7");
	color.addColorStop(0.29, "#123351");
	color.addColorStop(1, NIGHT);
	ctx.beginPath();
	ctx.moveTo(0, height);
	for (let i = -30; i <= 130; i++) ctx.lineTo(...ground(i / 100));
	ctx.lineTo(width, height);
	ctx.closePath();
	ctx.fillStyle = color;
	ctx.fill();
	stroke(ctx, ground, -0.3, 1.3, "#7fcbef", 1.5);
	if (near < far) stroke(ctx, ground, near, far, "#ffc16a6e", 9);
	stroke(ctx, ground, 0, Math.min(progress, far), AMBER, 2.5);
	ctx.setLineDash([5, 5]);
	stroke(ctx, (t) => ray(threshold, t), 0, 1, CYAN, 1.6, 1);
	ctx.setLineDash([]);
	stroke(ctx, (t) => ray(high, t), 0, 1, "#ffc16a55", 2, 1);
	stroke(
		ctx,
		(t) => (ray(high, t)[1] <= ground(t)[1] ? ray(high, t) : null),
		0,
		1,
		AMBER,
		2.3,
	);
	stroke(ctx, (t) => [x(0), baseline - eye * t], 0, 1, AMBER, 3, 1);
	stroke(ctx, (t) => [x(1), baseline - high * scale * t], 0, 1, CYAN, 3, 1);
	stroke(
		ctx,
		(t) => [x(1), baseline - t * scale],
		low,
		high,
		"#bdeeff88",
		11,
		1,
	);
	const label = annotations(ctx, view);
	label(ground(0), investigation.origin.name, -1, 1);
	label(ground(1), investigation.destination.name, 1, 1);
	pin(ctx, ray(high, 0), AMBER);
	pin(ctx, ray(high, 1), AMBER);
	dot(ctx, ...ground(progress), 6, NIGHT);
	dot(ctx, ...ground(progress), 4, PAPER);

	const value = (n) => Number(n.toPrecision(4));
	const meters = (n) => `${value(n)} m`;
	ctx.textAlign = "center";
	ctx.textBaseline = "bottom";
	ctx.shadowColor = NIGHT;
	ctx.shadowBlur = 4;
	const caption = (position, y, title, min, max) => {
		if (min < max) {
			ctx.fillStyle = "#d8e0e9";
			ctx.font = `400 ${small ? 12 : 13}px ${SANS}`;
			ctx.fillText(
				`${value(min)}–${meters(max)} range`,
				position,
				y,
				width * 0.32,
			);
			y -= small ? 15 : 18;
		}
		ctx.fillStyle = PAPER;
		ctx.font = `600 ${small ? 13 : 15}px ${SANS}`;
		ctx.fillText(title, position, y, width * 0.32);
	};
	const { tolerance } = investigation;
	caption(
		x(0),
		baseline - eye - 13,
		`Eye ${meters(observed)}`,
		Math.max(0, observed - tolerance),
		observed + tolerance,
	);
	caption(
		x(1),
		baseline - Math.max(high, threshold) * scale - 13,
		`Target ${meters(high)}`,
		low,
		high,
	);
	ctx.shadowBlur = 0;
	ctx.font = `500 ${small ? 12 : 14}px ${SANS}`;
	ctx.textBaseline = "middle";
	const key = `${meters(threshold)} needed  ·  Heights exaggerated`;
	const y = baseline + (small ? 62 : 78);
	const span = Math.min(width - 48, ctx.measureText(key).width);
	ctx.fillStyle = CYAN;
	ctx.fillText(key, cx + 14, y, span);
	ctx.setLineDash([5, 5]);
	stroke(ctx, (t) => [cx - span / 2 - 14 + t * 24, y], 0, 1, CYAN, 1.6, 1);
	ctx.setLineDash([]);
}

function front(ctx, view, origin, angle, color) {
	if (angle <= 0 || angle > Math.PI) return;
	const lat = origin.lat * RAD,
		lon = origin.lon * RAD;
	const axis = point(lat, lon),
		east = point(0, lon + Math.PI / 2),
		north = point(lat + Math.PI / 2, lon);
	const r = Math.sin(angle),
		z = Math.cos(angle);
	stroke(
		ctx,
		(t) => {
			const x = r * Math.cos(t),
				y = r * Math.sin(t);
			return view.project(
				axis.map((n, i) => z * n + x * east[i] + y * north[i]),
			);
		},
		0,
		2 * Math.PI,
		color,
		1.7,
		200,
	);
}

const plane = new Path2D(
	"M13 0L9 2H3L-4 11H-6L-3 2L-8 1.6L-11 5H-12L-11 0L-12-5H-11L-8-1.6L-3-2L-6-11H-4L3-2H9Z",
);

function aircraft(ctx, marker, next) {
	ctx.save();
	ctx.translate(...marker);
	ctx.rotate(Math.atan2(next[1] - marker[1], next[0] - marker[0]));
	ctx.strokeStyle = "#4b2d0d";
	ctx.lineWidth = 1.2;
	ctx.stroke(plane);
	ctx.fillStyle = "#fff7df";
	ctx.fill(plane);
	ctx.restore();
}

function wavefronts(ctx, view, path, origin, scenario, inner, outer) {
	const { low, high } = scenario;
	const { width, height, field } = view;
	const speeds = low === high ? [high] : [low, high];
	const y = (height + field) / 2;
	ctx.save();
	ctx.fillStyle = NIGHT;
	ctx.fillRect(0, field, width, height - field);
	ctx.font = `600 ${width < 510 ? 12 : 14}px ${SANS}`;
	ctx.textAlign = "left";
	ctx.textBaseline = "middle";
	const title = speeds.length === 1 ? "Wavefront" : "Wavefronts";
	const heading = ctx.measureText(title).width;
	const gap = width < 510 ? 12 : 22;
	const keyWidth = 28;
	const values = speeds.map((n) => `${Number(n.toPrecision(4))} m/s`);
	const span = Math.min(
		(width - heading - 16) / values.length - keyWidth - gap,
		Math.max(...values.map((v) => ctx.measureText(v).width)),
	);
	let x = (width - heading - values.length * (gap + keyWidth + span)) / 2;
	ctx.fillStyle = PAPER;
	ctx.fillText(title, x, y);
	x += heading;
	for (const [i, speed] of speeds.entries()) {
		const fast = speed === high;
		const color = fast ? AMBER : CYAN;
		ctx.setLineDash(fast ? [] : [4, 5]);
		ctx.save();
		ctx.beginPath();
		ctx.rect(0, 0, width, field);
		ctx.clip();
		ctx.shadowColor = NIGHT;
		ctx.shadowBlur = 3;
		front(ctx, view, origin, path.arc * (fast ? outer : inner), color);
		ctx.restore();
		x += gap;
		stroke(ctx, (t) => [x + t * 21, y], 0, 1, color, 2, 1);
		ctx.fillStyle = color;
		ctx.fillText(values[i], x + keyWidth, y, span);
		x += keyWidth + span;
	}
	ctx.restore();
}

function plot(ctx, view, path, investigation, report, index, progress) {
	const { kind, origin, destination } = investigation;
	const finding = report?.findings?.[index];
	const profile = path.local && localProfile(ctx, view, path, report, kind);
	const at = profile || ((t) => view.project(path.at(t)));
	const a = at(0),
		b = at(1);
	const [inner, outer] = reach(report, index, investigation, progress);
	const near = clamp(inner),
		far = clamp(outer);
	ctx.lineCap = "round";
	if (kind === "horizon" && finding) {
		section(ctx, view, investigation, finding, index, progress, near, far);
		return;
	}
	const scenario = investigation.scenarios[index];
	if (kind === "sound" && scenario) {
		wavefronts(ctx, view, path, origin, scenario, inner, outer);
		// Keep the key clear of the route and pins at any zoom.
		ctx.beginPath();
		ctx.rect(0, 0, view.width, view.field);
		ctx.clip();
	}
	stroke(ctx, at, 0, 1, "#04111fcd", 4);
	ctx.setLineDash([4, 5]);
	stroke(ctx, at, 0, 1, PAPER, 1.7);
	ctx.setLineDash([]);
	if (far > 0) {
		ctx.shadowColor = "#ff9f29";
		ctx.shadowBlur = 6;
		if (near < far) stroke(ctx, at, near, far, "#ffc16a77", 9);
		stroke(ctx, at, 0, far, AMBER, 2.8);
		ctx.shadowBlur = 0;
	}

	const side = a && b && a[0] > b[0] ? 1 : -1;
	const vertical = a && b && a[1] < b[1] ? -1 : 1;
	const compare = kind === "journey" && report?.findings.length === 2;
	// Offset the second track perpendicular to the route, including polar routes.
	const rival = (t) => {
		const p = at(t);
		if (!p) return null;
		const next = at(t + 0.001) || p;
		const dx = next[0] - p[0],
			dy = next[1] - p[1];
		const shift = (-side * 16) / (Math.hypot(dx, dy) || 1);
		return [p[0] - dy * shift, p[1] + dx * shift];
	};
	const label = annotations(ctx, view, compare ? [at, rival] : [at]);
	label(a, origin.name, side, path.local ? 1 : vertical);
	label(b, destination.name, -side, path.local ? 1 : -vertical);
	if (compare) {
		const [low, high] = reach(report, 1 - index, investigation, progress).map(
			(n) => clamp(n),
		);
		stroke(ctx, rival, low, high, NIGHT, 5);
		stroke(ctx, rival, low, high, CYAN, 2.5);
		const end = rival(high);
		if (end) {
			label(end, investigation.scenarios[1 - index].name, -side, 1, true);
			dot(ctx, ...end, 5, NIGHT);
			dot(ctx, ...end, 3.5, CYAN);
		}
	}
	pin(ctx, a, AMBER);
	pin(ctx, b, far >= 1 ? AMBER : PAPER);

	const marker = at(far);
	const next = at(far + 0.001);
	if (marker && far > 0 && far < 1) {
		if (
			kind === "journey" &&
			next &&
			/\b(concorde|jet|flight|aircraft|plane)\b/i.test(scenario.name)
		) {
			aircraft(ctx, marker, next);
		} else {
			dot(ctx, ...marker, 6, NIGHT);
			dot(ctx, ...marker, 4.5, AMBER);
			dot(ctx, ...marker, 2.5, PAPER);
		}
	}
}

function json(element, attribute) {
	const value = element.getAttribute(attribute);
	if (!value) return null;
	try {
		return JSON.parse(value);
	} catch (error) {
		console.warn(`Invalid ${attribute} for plumb-orbit`, error);
		return null;
	}
}

// Give the same key to keyboard and screen reader users, including the
// full comparison name when a narrow canvas needs an ellipsis.
function describe(investigation, index, finding) {
	const scenario = investigation?.scenarios[index];
	if (!scenario) return "";
	const { name, low, high } = scenario;
	if (investigation.kind === "sound") {
		return low === high
			? `${name}. Wavefront at ${high} m/s.`
			: `${name}. Dashed wavefront at ${low} m/s, solid at ${high} m/s.`;
	}
	if (investigation.kind === "horizon") {
		if (!finding) return name;
		return `${name}. Sample sightline from ${investigation.observed} m to ${high} m. Dashed line shows the minimum target height of ${Number(finding.threshold.toPrecision(4))} m. Heights exaggerated.`;
	}
	return investigation.scenarios.length === 2
		? `${name} compared with ${investigation.scenarios[1 - index].name} on the parallel track.`
		: name;
}

class PlumbOrbit extends HTMLElement {
	static observedAttributes = [
		"case-json",
		"report-json",
		"scenario",
		"progress",
		"reset",
		"zoom",
	];
	base = canvas(1, 1);
	overlay = canvas(1, 1);
	pointers = new Map();
	zoom = 1;
	dirty = true;

	constructor() {
		super();
		const root = this.attachShadow({ mode: "open" });
		const style = document.createElement("style");
		style.textContent = `
      :host{display:block;position:relative;overflow:hidden;background:${NIGHT};touch-action:none;cursor:grab;user-select:none}
      :host(:focus-visible){outline:2px solid ${AMBER};outline-offset:-3px}
      :host(:active){cursor:grabbing}
      canvas{position:absolute;inset:0;width:100%;height:100%;pointer-events:none}
    `;
		root.append(style, this.base, this.overlay);
	}

	connectedCallback() {
		this.tabIndex = 0;
		this.setAttribute("role", "group");
		this.controller = new AbortController();
		const { signal } = this.controller;
		this.observer = new ResizeObserver(() => this.schedule(true));
		this.observer.observe(this);
		this.addEventListener("keydown", this.onKey, { signal });
		this.addEventListener("wheel", this.onWheel, { passive: false, signal });
		this.addEventListener("pointerdown", this.onDown, { signal });
		this.addEventListener("pointermove", this.onMove, { signal });
		this.addEventListener("lostpointercapture", this.onUp, { signal });
		this.maps = atlas();
		imagery(signal).then((maps) => {
			if (!signal.aborted && maps) {
				this.maps = maps;
				this.schedule(true);
			}
		});
		this.schedule(true);
	}

	disconnectedCallback() {
		this.controller.abort();
		this.observer.disconnect();
		cancelAnimationFrame(this.frame);
		clearTimeout(this.endMovement);
		this.pointers.clear();
		this.frame = 0;
		this.moving = false;
		this.maps = null;
		this.base.width = this.overlay.width = 1;
	}

	attributeChangedCallback(key, oldValue, value) {
		if (oldValue === value) return;
		if (key === "case-json") {
			const data = json(this, key);
			this.investigation = data;
			if (data?.origin && data?.destination) {
				const { origin, destination } = data;
				this.setAttribute(
					"aria-label",
					`Interactive Earth from ${origin.name} to ${destination.name}. Arrow keys rotate, plus and minus zoom, Home recenters.`,
				);
				const path = route(origin, destination, data.kind);
				const previous = this.path;
				this.path = path;
				if (
					path.lat !== previous?.lat ||
					path.lon !== previous?.lon ||
					path.arc !== previous?.arc ||
					path.kind !== previous?.kind ||
					path.local !== previous?.local ||
					path.vertical !== previous?.vertical
				) {
					this.reset();
				}
			} else this.path = null;
		}
		if (key === "report-json") this.report = json(this, key);
		if (key === "case-json" || key === "report-json" || key === "scenario") {
			const index = Number(this.getAttribute("scenario"));
			this.setAttribute(
				"aria-description",
				describe(this.investigation, index, this.report?.findings?.[index]),
			);
		}
		if (key === "reset") this.reset();
		if (key === "zoom")
			this.setZoom(this.zoom * 1.2 ** (Number(value) - Number(oldValue)));
		this.schedule();
	}

	reset() {
		if (!this.path) return;
		const tilt = this.path.local
			? 0
			: clamp((Math.PI - this.path.arc) * 0.35, 0, 0.19) *
				(1 - this.path.vertical);
		this.lat = clamp(this.path.lat - tilt, -Math.PI / 2, Math.PI / 2);
		this.lon = this.path.lon;
		this.zoom = 1;
		this.schedule(true);
	}

	setZoom(value) {
		this.zoom = clamp(value, 0.55, 4);
		this.schedule(true);
	}

	rotate(dx, dy) {
		this.lon = (this.lon + dx) % (2 * Math.PI);
		this.lat = clamp(this.lat + dy, -Math.PI / 2, Math.PI / 2);
		this.schedule(true);
	}

	onKey = (event) => {
		if (!this.path || event.ctrlKey || event.metaKey || event.altKey) return;
		const step = 0.1 / this.zoom;
		switch (event.key) {
			case "Home":
				this.reset();
				break;
			case "ArrowUp":
				this.rotate(0, step);
				break;
			case "ArrowDown":
				this.rotate(0, -step);
				break;
			case "ArrowLeft":
				this.rotate(-step, 0);
				break;
			case "ArrowRight":
				this.rotate(step, 0);
				break;
			case "+":
			case "=":
				this.setZoom(this.zoom * 1.2);
				break;
			case "-":
				this.setZoom(this.zoom / 1.2);
				break;
			default:
				return;
		}
		event.preventDefault();
	};

	onWheel = (event) => {
		event.preventDefault();
		const delta = event.deltaY * (event.deltaMode === 0 ? 1 : 16);
		this.interact();
		this.setZoom(this.zoom * Math.exp(-clamp(delta, -150, 150) * 0.0018));
	};

	onDown = (event) => {
		if (event.button !== 0 || !this.path) return;
		this.setPointerCapture(event.pointerId);
		this.pointers.set(event.pointerId, event);
	};

	onUp = (event) => this.pointers.delete(event.pointerId);

	onMove = (event) => {
		const previous = this.pointers.get(event.pointerId);
		if (!previous || !this.view) return;
		this.pointers.set(event.pointerId, event);
		this.interact();
		if (this.pointers.size === 2) {
			const other = Array.from(this.pointers.values()).find(
				(p) => p.pointerId !== event.pointerId,
			);
			const span = (p) =>
				Math.max(
					1,
					Math.hypot(p.clientX - other.clientX, p.clientY - other.clientY),
				);
			this.setZoom((this.zoom * span(event)) / span(previous));
		} else if (this.pointers.size === 1) {
			const { radius, lens, k } = this.view;
			const scale = (1 - k) / (radius * lens);
			this.rotate(
				(previous.clientX - event.clientX) * scale,
				(event.clientY - previous.clientY) * scale,
			);
		}
	};

	interact() {
		this.moving = true;
		clearTimeout(this.endMovement);
		this.endMovement = setTimeout(() => {
			this.moving = false;
			this.schedule(true);
		}, 110);
	}

	schedule(redrawEarth = false) {
		this.dirty ||= redrawEarth;
		if (this.frame || !this.isConnected) return;
		this.frame = requestAnimationFrame(() => {
			this.frame = 0;
			this.render();
		});
	}

	render() {
		const width = this.clientWidth,
			height = this.clientHeight;
		if (!width || !height || !this.maps) return;
		const ratio = Math.min(2, window.devicePixelRatio);
		for (const layer of [this.base, this.overlay]) {
			if (
				layer.width !== Math.round(width * ratio) ||
				layer.height !== Math.round(height * ratio)
			) {
				layer.width = Math.round(width * ratio);
				layer.height = Math.round(height * ratio);
				this.dirty = true;
			}
		}
		const ctx = this.overlay.getContext("2d");
		ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
		ctx.clearRect(0, 0, width, height);
		if (!this.path) return;
		if (this.dirty) {
			this.view = camera(
				width,
				height,
				this.path,
				this.lat,
				this.lon,
				this.zoom,
			);
			const base = this.base.getContext("2d");
			base.setTransform(ratio, 0, 0, ratio, 0, 0);
			drawEarth(base, this.view, this.maps, ratio, this.moving);
			this.dirty = false;
		}
		ctx.save();
		plot(
			ctx,
			this.view,
			this.path,
			this.investigation,
			this.report,
			Number(this.getAttribute("scenario")),
			clamp(Number(this.getAttribute("progress"))),
		);
		ctx.restore();
	}
}

customElements.define("plumb-orbit", PlumbOrbit);
