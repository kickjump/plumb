// Use the number inputs as the only record of a point. A half-entered or
// out-of-range pair has no pin, even when the field previously held a zero.
function coordinate(input) {
	return input.validity.valid ? input.valueAsNumber : Number.NaN;
}

function clamp(value, min, max) {
	return Math.max(min, Math.min(max, value));
}

const directions = {
	ArrowLeft: [-1, 0],
	ArrowRight: [1, 0],
	ArrowUp: [0, 1],
	ArrowDown: [0, -1],
};

class PlumbLocator extends HTMLElement {
	constructor() {
		super();
		const root = this.attachShadow({ mode: "open" });
		root.innerHTML = `
			<style>
				:host { display:block; min-width:0; color:var(--ink,#30263c); font:14px/1.4 var(--sans,sans-serif) }
				[hidden] { display:none !important }
				button { background:transparent; border:0; padding:0; min-height:40px; border-radius:5px; cursor:pointer; color:inherit; font:inherit; font-weight:600 }
				button:focus-visible { outline:2px solid #855000; outline-offset:2px }
				button:disabled { cursor:default; color:var(--muted,#615768) }
				button:enabled:hover { background:var(--tint,#efe5cf) }
				header, #toggle, #zoom { display:flex; align-items:center }
				header { justify-content:space-between; flex-wrap:wrap }
				#toggle { gap:6px; padding:0 6px }
				#zoom button { width:40px; display:grid; place-items:center }
				#zoom svg { width:16px; height:16px; stroke:currentColor; stroke-width:2 }
				#zoom span { min-width:32px; text-align:center; font:600 13px var(--mono,monospace) }
				#places { display:grid; grid-template-columns:1fr 1fr; gap:4px; margin:4px 0 8px }
				#places button { padding:5px 0; box-shadow:inset 0 0 0 1px var(--rule,#d5c9b7) }
				#places button[aria-pressed=true] { background:var(--ink,#30263c); color:var(--paper,#fffaf0); box-shadow:none }
				#places button::before { content:""; display:inline-block; width:7px; height:7px; border:2px solid; border-radius:50%; margin-right:6px }
				#places button[aria-pressed=true]::before { background:var(--brass,#ffc16a); border-color:var(--brass,#ffc16a) }
				#places small { display:block; font:12px/1.5 var(--mono,monospace) }
				#map { display:block; position:relative; overflow:clip; width:100%; aspect-ratio:2; background:var(--night,#060d17); cursor:crosshair; touch-action:manipulation }
				#map:disabled { cursor:wait }
				#map:disabled #image { visibility:hidden }
				#world, #image, #image > *, #world::after { position:absolute; inset:0; width:100%; height:100%; pointer-events:none }
				#world::after { content:""; background-image:linear-gradient(#fff3 1px, transparent 1px),linear-gradient(90deg,#fff3 1px, transparent 1px); background-size:calc(100% / 12) calc(100% / 6) }
				.pin { position:absolute; transform:translate(-50%,-50%); width:8px; height:8px; border-radius:50%; border:2px solid var(--paper,#fffaf0); background:#060d17; box-shadow:0 0 0 2px #060d17; z-index:1 }
				.pin.active { background:var(--brass,#ffc16a); border-color:#060d17; box-shadow:0 0 0 2px var(--brass,#ffc16a),0 0 0 3px #060d17; z-index:2 }
				p { margin:6px 0 0; color:var(--muted,#615768); font-size:13px }
			</style>
			<header>
				<button type="button" id="toggle" aria-controls="panel" aria-expanded="false">
					<svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8">
						<path d="M20 10c0 5-8 12-8 12s-8-7-8-12a8 8 0 1 1 16 0Z"/><circle cx="12" cy="10" r="2.8"/>
					</svg><span>Choose on map</span>
				</button>
				<div id="zoom" hidden>
					<button type="button" aria-label="Zoom map out">
						<svg aria-hidden="true" viewBox="0 0 16 16"><path d="M2 8h12"/></svg>
					</button>
					<span aria-live="polite"></span>
					<button type="button" aria-label="Zoom map in">
						<svg aria-hidden="true" viewBox="0 0 16 16"><path d="M2 8h12M8 2v12"/></svg>
					</button>
				</div>
			</header>
			<div id="panel" hidden>
				<div id="places" role="group" aria-label="Place a pin">
					<button type="button" value="from">Origin<small></small></button>
					<button type="button" value="to">Destination<small></small></button>
				</div>
				<button type="button" id="map" aria-describedby="hint">
					<span id="world" aria-hidden="true">
						<span id="image"></span>
						<span class="pin"></span><span class="pin"></span>
					</span>
				</button>
				<p id="hint">Tap for an approximate location. Use arrow keys to adjust, Shift for finer steps.</p>
			</div>
		`;
		this.toggle = root.getElementById("toggle");
		this.panel = root.getElementById("panel");
		this.zoom = root.getElementById("zoom");
		this.map = root.getElementById("map");
		this.world = root.getElementById("world");
		this.image = root.getElementById("image");
		this.places = root.querySelectorAll("#places button");
		this.pins = root.querySelectorAll(".pin");
		this.toggle.onclick = () =>
			this.panel.hidden ? this.open() : this.close();
		this.zoom.firstElementChild.onclick = () => this.setZoom(this.scale / 2);
		this.zoom.lastElementChild.onclick = () => this.setZoom(this.scale * 2);
		for (const button of this.places) {
			button.onclick = () => {
				this.active = button.value;
				// A new point might be anywhere, outside the previous pin's detail view.
				if (this.fields(this.active).map(coordinate).every(Number.isFinite))
					this.render(true);
				else this.setZoom(1);
			};
		}
		this.map.onclick = (event) => {
			if (!event.detail) {
				// Enter or Space can start a new pin without erasing existing values.
				this.nudge(0, 0);
				return;
			}
			const box = this.world.getBoundingClientRect();
			const lon = ((event.clientX - box.left) / box.width) * 360 - 180;
			const lat = 90 - ((event.clientY - box.top) / box.height) * 180;
			this.pick(lon, lat);
		};
		this.map.onkeydown = (event) => {
			if (event.ctrlKey || event.metaKey || event.altKey) return;
			const direction = directions[event.key];
			if (!direction) return;
			event.preventDefault();
			const step = event.shiftKey ? 0.01 : 1 / this.scale;
			this.nudge(direction[0] * step, direction[1] * step);
		};
	}

	disconnectedCallback() {
		this.close();
	}

	open() {
		this.form = this.closest("form");
		if (!this.form) return;
		this.controller = new AbortController();
		const { signal } = this.controller;
		this.form.addEventListener(
			"input",
			(event) => {
				const match = /^(from|to)-(lat|lon)$/.exec(event.target.name);
				if (!match) return;
				this.active = match[1];
				this.render();
			},
			{ signal },
		);
		this.form.addEventListener(
			"reset",
			() => {
				queueMicrotask(() => {
					if (!signal.aborted) this.render(true);
				});
			},
			{ signal },
		);
		this.toggle.setAttribute("aria-expanded", "true");
		this.toggle.lastElementChild.textContent = "Hide map";
		this.panel.hidden = this.zoom.hidden = false;
		this.active = "from";
		this.setZoom(1);
		this.loadImage(signal);
	}

	async loadImage(signal) {
		this.map.disabled = true;
		const photo = new Image();
		photo.alt = "";
		photo.src = "/assets/generated/globe/standard/day.jpg";
		this.image.replaceChildren(photo);
		try {
			await photo.decode();
		} catch {
			if (signal.aborted) return;
			const { atlas, canvas } = await import("./orbit-earth.js");
			if (signal.aborted) return;
			const { day } = atlas();
			const chart = canvas(day.width, day.height);
			chart.getContext("2d").putImageData(day, 0, 0);
			this.image.replaceChildren(chart);
		}
		if (!signal.aborted) this.map.disabled = false;
	}

	close() {
		this.controller?.abort();
		this.form = null;
		this.toggle.setAttribute("aria-expanded", "false");
		this.toggle.lastElementChild.textContent = "Choose on map";
		this.panel.hidden = this.zoom.hidden = true;
		this.image.querySelector("img")?.removeAttribute("src");
		this.image.replaceChildren();
	}

	fields(name) {
		return [
			this.form.elements[`${name}-lon`],
			this.form.elements[`${name}-lat`],
		];
	}

	nudge(dx, dy) {
		const [lon, lat] = this.fields(this.active).map(coordinate);
		this.pick((lon || 0) + dx, (lat || 0) + dy);
	}

	pick(lon, lat) {
		const fields = this.fields(this.active);
		const values = [clamp(lon, -180, 180), clamp(lat, -90, 90)];
		const changed = [];
		for (const [index, field] of fields.entries()) {
			if (field.valueAsNumber === values[index]) continue;
			field.valueAsNumber = Number(values[index].toFixed(4));
			changed.push(field);
		}
		for (const field of changed)
			field.dispatchEvent(new Event("input", { bubbles: true }));
	}

	setZoom(scale) {
		this.scale = scale;
		this.zoom.firstElementChild.disabled = scale === 1;
		this.zoom.lastElementChild.disabled = scale === 16;
		this.zoom.querySelector("span").textContent = `${scale}×`;
		this.render(true);
	}

	render(recenter = false) {
		for (const [index, button] of this.places.entries()) {
			const [lon, lat] = this.fields(button.value).map(coordinate);
			const valid = Number.isFinite(lon) && Number.isFinite(lat);
			const active = this.active === button.value;
			const pin = this.pins[index];
			pin.hidden = !valid;
			pin.classList.toggle("active", active);
			button.setAttribute("aria-pressed", String(active));
			const label = valid ? `${lat.toFixed(2)}°, ${lon.toFixed(2)}°` : "No pin";
			const readout = button.querySelector("small");
			if (readout.textContent !== label) readout.textContent = label;
			const x = valid ? (lon + 180) / 360 : 0.5;
			const y = valid ? (90 - lat) / 180 : 0.5;
			pin.style.left = `${100 * x}%`;
			pin.style.top = `${100 * y}%`;
			if (!active) continue;
			this.map.setAttribute(
				"aria-label",
				`Set ${button.firstChild.textContent} on map. ${label}`,
			);
			const span = 1 / this.scale;
			if (
				recenter ||
				x < this.left ||
				x > this.left + span ||
				y < this.top ||
				y > this.top + span
			) {
				this.left = clamp(x - span / 2, 0, 1 - span);
				this.top = clamp(y - span / 2, 0, 1 - span);
				this.world.style.width =
					this.world.style.height = `${100 * this.scale}%`;
				this.world.style.left = `${-100 * this.left * this.scale}%`;
				this.world.style.top = `${-100 * this.top * this.scale}%`;
			}
		}
	}
}

customElements.define("plumb-locator", PlumbLocator);
