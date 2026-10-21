import { escapeHtml } from "../format.ts";

/** Any OpenAI-compatible chat endpoint: Ollama, OpenRouter, LM Studio, a hosted provider. */
interface ModelSettings {
  readonly baseUrl: string;
  readonly model: string;
  readonly apiKey: string;
}

const SETTINGS_KEY = "plumb.model";
const DEFAULT_SETTINGS: ModelSettings = { baseUrl: "http://localhost:11434/v1", model: "llama3.2", apiKey: "" };

const SYSTEM_PROMPT = `You are an investigative analyst inside Plumb, a tool that tests claims about real events against maps and physics.
Use ONLY the FACT SHEET. Every number you cite must come from it. Distinguish what was computed from what was claimed.
If a question needs data that is not in the fact sheet, say which measurement or evidence would answer it.
Never state more certainty than the tests support. Be brief: short paragraphs, plain words.
No tables or headings; this renders in a narrow panel.`;

const SUGGESTIONS = [
  "Which claim is weakest, and why?",
  "What would have to be true for the viral clip to be genuine?",
  "Write a three-line summary I could share.",
];

/** Bring-your-own-model question box. The model narrates the fact sheet; the engine does the physics. */
export class AskPanel {
  readonly element = document.createElement("section");
  private settings: ModelSettings;
  /** Whether the investigator chose these settings, rather than running on defaults. */
  private customised: boolean;
  /** Model ids the endpoint says it serves; empty until discovered. */
  private available: readonly string[] = [];
  private readonly answer: HTMLElement;
  private readonly input: HTMLTextAreaElement;
  private readonly settingsForm: HTMLFormElement;
  private readonly modelButton: HTMLButtonElement;
  private abort: AbortController | undefined;

  constructor(private readonly facts: () => string) {
    const stored = loadSettings();
    this.settings = stored ?? DEFAULT_SETTINGS;
    this.customised = stored !== undefined;
    this.element.className = "ask";
    this.element.innerHTML = `
      <header class="ask__head">
        <span class="label">Ask a model</span>
        <button class="ghost-button ask__model" type="button" aria-expanded="false"></button>
      </header>
      <form class="ask__settings" hidden>
        <label><span>Endpoint</span><input name="baseUrl" type="url" required spellcheck="false" /></label>
        <label><span>Model</span><input name="model" required spellcheck="false" list="plumb-models" /></label>
        <datalist id="plumb-models"></datalist>
        <label><span>API key</span><input name="apiKey" type="password" autocomplete="off" placeholder="optional for local models" /></label>
        <p class="ask__note">Any OpenAI-compatible endpoint. Saved only in this browser.</p>
        <button type="submit" class="solid-button">Save</button>
      </form>
      <div class="ask__answer" aria-live="polite"></div>
      <div class="ask__chips">${SUGGESTIONS.map((s) => `<button type="button" class="chip">${escapeHtml(s)}</button>`).join("")}</div>
      <form class="ask__form">
        <textarea rows="1" placeholder="Ask about this case…" aria-label="Question"></textarea>
        <button type="submit" class="solid-button">Ask</button>
      </form>`;

    this.answer = this.element.querySelector(".ask__answer")!;
    this.input = this.element.querySelector("textarea")!;
    this.settingsForm = this.element.querySelector(".ask__settings")!;
    this.modelButton = this.element.querySelector(".ask__model")!;
    this.renderModel();
    void this.discoverModels();

    this.modelButton.addEventListener("click", () => {
      const open = this.settingsForm.hidden;
      this.settingsForm.hidden = !open;
      this.modelButton.setAttribute("aria-expanded", String(open));
      if (open) {
        for (const [name, value] of Object.entries(this.settings)) {
          const input = this.settingsForm.elements.namedItem(name);
          if (input instanceof HTMLInputElement) input.value = value;
        }
      }
    });
    this.settingsForm.addEventListener("submit", (event) => {
      event.preventDefault();
      const data = new FormData(this.settingsForm);
      this.settings = {
        baseUrl: String(data.get("baseUrl") ?? "").replace(/\/+$/, ""),
        model: String(data.get("model") ?? ""),
        apiKey: String(data.get("apiKey") ?? ""),
      };
      saveSettings(this.settings);
      this.customised = true;
      this.settingsForm.hidden = true;
      this.modelButton.setAttribute("aria-expanded", "false");
      this.renderModel();
      void this.discoverModels();
    });
    this.element.querySelector(".ask__chips")!.addEventListener("click", (event) => {
      const chip = (event.target as HTMLElement).closest(".chip");
      if (chip?.textContent) void this.ask(chip.textContent);
    });
    this.element.querySelector(".ask__form")!.addEventListener("submit", (event) => {
      event.preventDefault();
      const question = this.input.value.trim();
      if (question) void this.ask(question);
    });
    this.input.addEventListener("keydown", (event) => {
      if (event.key === "Enter" && !event.shiftKey) {
        event.preventDefault();
        this.element.querySelector<HTMLFormElement>(".ask__form")!.requestSubmit();
      }
    });
  }

  private renderModel(): void {
    this.modelButton.textContent = `${this.settings.model} ▾`;
  }

  /**
   * Ask the endpoint which models it serves, offer them in the settings, and on
   * defaults switch to the first chat model if the default isn't installed.
   */
  private async discoverModels(): Promise<void> {
    try {
      this.available = await listModels(this.settings);
    } catch {
      // Discovery is a convenience; asking a question reports the real failure.
      this.available = [];
      return;
    }
    const datalist = this.element.querySelector("datalist")!;
    datalist.innerHTML = this.available.map((id) => `<option value="${escapeHtml(id)}"></option>`).join("");
    const chatModel = this.available.find((id) => !/embed/i.test(id));
    if (!this.customised && chatModel && !this.available.includes(this.settings.model)) {
      this.settings = { ...this.settings, model: chatModel };
      this.renderModel();
    }
  }

  private async ask(question: string): Promise<void> {
    this.abort?.abort();
    const abort = new AbortController();
    this.abort = abort;
    this.input.value = "";
    this.answer.innerHTML = `<p class="ask__question">${escapeHtml(question)}</p><div class="ask__reply is-pending"></div>`;
    const reply = this.answer.querySelector<HTMLElement>(".ask__reply")!;
    let text = "";
    try {
      for await (const token of streamChat(this.settings, this.facts(), question, abort.signal)) {
        text += token;
        reply.innerHTML = renderReply(text);
      }
      if (!text) reply.textContent = "The model returned nothing.";
    } catch (error) {
      if (abort.signal.aborted) return;
      const reason = error instanceof Error ? error.message : String(error);
      if (this.available.length > 0 && !this.available.includes(this.settings.model)) {
        reply.innerHTML = `<span class="ask__error">${escapeHtml(this.settings.baseUrl)} doesn’t serve “${escapeHtml(this.settings.model)}”.</span><br>It offers: ${this.available.slice(0, 6).map(escapeHtml).join(", ")}. Pick one in the model menu.`;
        return;
      }
      reply.innerHTML = `<span class="ask__error">Could not reach ${escapeHtml(this.settings.model)} at ${escapeHtml(this.settings.baseUrl)}: ${escapeHtml(reason)}</span><br>Open the model menu to point Plumb at Ollama, OpenRouter or any OpenAI-compatible endpoint.`;
    } finally {
      reply.classList.remove("is-pending");
    }
  }
}

function authHeaders(settings: ModelSettings): Record<string, string> {
  return settings.apiKey ? { authorization: `Bearer ${settings.apiKey}` } : {};
}

/** Model ids from an OpenAI-compatible `GET /models`. */
async function listModels(settings: ModelSettings): Promise<string[]> {
  const response = await fetch(`${settings.baseUrl}/models`, { headers: authHeaders(settings) });
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  const body: unknown = await response.json();
  if (typeof body !== "object" || body === null || !Array.isArray((body as { data?: unknown }).data)) return [];
  return (body as { data: unknown[] }).data.flatMap((entry) =>
    typeof entry === "object" && entry !== null && typeof (entry as { id?: unknown }).id === "string"
      ? [(entry as { id: string }).id]
      : [],
  );
}

interface StreamChunk {
  readonly choices?: readonly { readonly delta?: { readonly content?: string | null } }[];
}

function isStreamChunk(value: unknown): value is StreamChunk {
  return typeof value === "object" && value !== null;
}

async function* streamChat(
  settings: ModelSettings,
  facts: string,
  question: string,
  signal: AbortSignal,
): AsyncGenerator<string> {
  const headers = { "content-type": "application/json", ...authHeaders(settings) };
  const response = await fetch(`${settings.baseUrl}/chat/completions`, {
    method: "POST",
    headers,
    signal,
    body: JSON.stringify({
      model: settings.model,
      stream: true,
      messages: [
        { role: "system", content: SYSTEM_PROMPT },
        { role: "user", content: `FACT SHEET\n${facts}\n\nQUESTION\n${question}` },
      ],
    }),
  });
  if (!response.ok || !response.body) throw new Error(`HTTP ${response.status}`);

  const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
  let buffer = "";
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    buffer += value;
    const lines = buffer.split("\n");
    buffer = lines.pop() ?? "";
    for (const line of lines) {
      const data = line.trim().replace(/^data:\s*/, "");
      if (!line.trim().startsWith("data:") || data === "[DONE]") continue;
      const parsed: unknown = JSON.parse(data);
      if (!isStreamChunk(parsed)) continue;
      const content = parsed.choices?.[0]?.delta?.content;
      if (content) yield content;
    }
  }
}

/** Escaped text with **bold**, *italic* and paragraph breaks; nothing else is interpreted. */
function renderReply(text: string): string {
  return escapeHtml(text)
    .replace(/\*\*(.+?)\*\*/g, "<b>$1</b>")
    .replace(/\*([^*\n]+?)\*/g, "<i>$1</i>")
    .split(/\n{2,}/)
    .map((p) => `<p>${p.replace(/\n/g, "<br>")}</p>`)
    .join("");
}

/** Settings the investigator saved in this browser, if any. */
function loadSettings(): ModelSettings | undefined {
  try {
    const stored = localStorage.getItem(SETTINGS_KEY);
    if (!stored) return undefined;
    const parsed: unknown = JSON.parse(stored);
    if (typeof parsed !== "object" || parsed === null) return undefined;
    const record = parsed as Record<string, unknown>;
    return {
      baseUrl: typeof record.baseUrl === "string" ? record.baseUrl : DEFAULT_SETTINGS.baseUrl,
      model: typeof record.model === "string" ? record.model : DEFAULT_SETTINGS.model,
      apiKey: typeof record.apiKey === "string" ? record.apiKey : "",
    };
  } catch {
    // Storage can be unavailable (private mode, blocked site data); defaults apply then.
    return undefined;
  }
}

function saveSettings(settings: ModelSettings): void {
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(settings));
  } catch {
    // Not persisting is acceptable: the settings still apply for this session.
  }
}
