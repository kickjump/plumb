import { coasts } from "./orbit-coasts.js";

const TAU = Math.PI * 2;

export function canvas(width, height) {
	const element = document.createElement("canvas");
	element.width = width;
	element.height = height;
	return element;
}

export function randomSequence() {
	let seed = 9837;
	return () => {
		seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
		return seed / 4294967296;
	};
}

// A small, shaded vector atlas keeps the same projection when the optional
// imagery from cargo xtask assets is unavailable.
export function atlas() {
	const map = canvas(1440, 720).getContext("2d");
	map.fillStyle = "#081b37";
	map.fillRect(0, 0, 1440, 720);
	const land = new Path2D(coasts);
	const color = map.createLinearGradient(0, 0, 0, 720);
	for (const [at, tint] of [
		[0, "#f6fdff"],
		[0.14, "#8299a1"],
		[0.23, "#557974"],
		[0.35, "#b9aa81"],
		[0.48, "#487760"],
		[0.7, "#888a6f"],
		[0.86, "#87a9b7"],
		[1, "#fafcff"],
	])
		color.addColorStop(at, tint);
	map.fillStyle = color;
	map.strokeStyle = "#77bccc";
	map.lineWidth = 1.5;
	map.stroke(land);
	map.fill(land, "evenodd");
	// Layered grain gives the chart texture without inventing geographic detail.
	const random = randomSequence();
	map.globalCompositeOperation = "overlay";
	for (const scale of [32, 12, 4, 1]) {
		const noise = canvas(1440 / scale, 720 / scale);
		const ctx = noise.getContext("2d");
		const pixels = ctx.createImageData(noise.width, noise.height);
		for (let i = 0; i < pixels.data.length; i += 4) {
			pixels.data[i] = pixels.data[i + 1] = pixels.data[i + 2] = random() * 255;
			pixels.data[i + 3] = 46;
		}
		ctx.putImageData(pixels, 0, 0);
		map.drawImage(noise, 0, 0, 1440, 720);
	}
	return { day: map.getImageData(0, 0, 1440, 720) };
}

async function texture(file, signal) {
	const response = await fetch(`/assets/generated/globe/standard/${file}`, {
		signal,
	});
	if (
		!response.ok ||
		!response.headers.get("content-type")?.startsWith("image/")
	)
		return;
	const image = await createImageBitmap(await response.blob());
	const { width, height } = image;
	const ctx = canvas(width, height).getContext("2d");
	ctx.drawImage(image, 0, 0);
	image.close();
	return ctx.getImageData(0, 0, width, height);
}

export async function imagery(signal) {
	const [day, night, surface] = await Promise.allSettled(
		["day.jpg", "night.jpg", "surface.png"].map((file) =>
			texture(file, signal),
		),
	);
	if (signal.aborted) return;
	for (const layer of [day, night, surface]) {
		if (layer.status === "rejected")
			console.warn("Unavailable globe texture", layer.reason);
	}
	if (day.value)
		return { day: day.value, night: night.value, surface: surface.value };
}

// Inverse of the perspective transform used for the overlays. A ray/sphere
// intersection per visible pixel avoids seams at the poles and the antimeridian.
// Only camera changes require a new raster. Playback draws on a separate layer.
export function planet(view, maps, resolution) {
	const { lat, lon, k, lens } = view;
	const side = Math.ceil(resolution);
	const disc = canvas(side, side);
	const ctx = disc.getContext("2d");
	const frame = ctx.createImageData(side, side);
	const out = frame.data;
	const { day, night, surface } = maps;
	const sin = Math.sin(lat),
		cos = Math.cos(lat);
	const offset = 0.5 + lon / TAU;
	for (let row = 0; row < side; row++) {
		const y = 1 - ((row + 0.5) * 2) / side;
		const edge = Math.sqrt(1 - y * y);
		const start = Math.ceil(((1 - edge) * side) / 2 - 0.5);
		for (let col = start; col < side - start; col++) {
			const x = ((col + 0.5) * 2) / side - 1;
			const r2 = x * x + y * y;
			const incidence = Math.sqrt(Math.max(0, 1 - r2));
			const z = (k * r2 + lens * lens * incidence) / (lens * lens + k * k * r2);
			const t = (1 - k * z) / lens;
			const u0 = offset + Math.atan2(x * t, z * cos - y * t * sin) / TAU;
			const u = u0 - Math.floor(u0);
			const v = Math.min(
				0.999999,
				0.5 -
					(Math.asin(Math.min(1, Math.max(-1, z * sin + y * t * cos))) * 2) /
						TAU,
			);
			const p =
				(((u * day.width) | 0) + ((v * day.height) | 0) * day.width) * 4;
			const red = day.data[p],
				green = day.data[p + 1],
				blue = day.data[p + 2];
			const water = Math.max(0, Math.min(1, (blue - green - 4) * 0.08));
			let relief = 0;
			if (surface) {
				const s =
					(((u * surface.width) | 0) +
						((v * surface.height) | 0) * surface.width) *
					4;
				relief =
					(surface.data[s] + surface.data[s + 1] - 256) *
					0.006 *
					(1 - surface.data[s + 2] / 255);
			}
			// The light is schematic, fixed to the camera, independent of case time.
			const light = Math.max(0, Math.min(1, 0.53 + 0.79 * x + 0.51 * y));
			const diffuse = (0.24 + 0.71 * light) * (1 + relief);
			const haze = (0.22 + 0.78 * light) * (0.09 + (1 - incidence) ** 2 * 0.83);
			const glint =
				Math.max(0, 1 - ((x - 0.52) ** 2 + (y - 0.78) ** 2) * 2.5) ** 3 *
				water *
				0.48;
			const city = night
				? night.data[
						(((u * night.width) | 0) + ((v * night.height) | 0) * night.width) *
							4
					] *
					(1.16 - 0.94 * light)
				: 0;
			const i = (row * side + col) * 4;
			out[i] =
				(red * 0.82 + green * 0.1) * diffuse +
				58 * haze +
				145 * glint +
				1.22 * city;
			out[i + 1] =
				(green * 0.91 + red * 0.09 + 16 * water) * diffuse +
				154 * haze +
				148 * glint +
				0.79 * city;
			out[i + 2] =
				(blue * 0.85 + green * 0.14 + 32 * water) * diffuse +
				246 * haze +
				144 * glint +
				0.34 * city +
				8;
			out[i + 3] = 255;
		}
	}
	ctx.putImageData(frame, 0, 0);
	return disc;
}
