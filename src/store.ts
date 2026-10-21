import type { CaseFile } from "./case.ts";
import type { Pace } from "./physics/movement.ts";

export type Selection =
  { readonly kind: "sighting"; readonly id: string } | { readonly kind: "leg"; readonly toId: string };

/** A request to flood the street network outward from a sighting. */
export interface BloomRequest {
  readonly originId: string;
  readonly pace: Pace;
  /** How far ahead in time to grow, seconds. */
  readonly budgetS: number;
  /** Bumped to replay the growth animation. */
  readonly generation: number;
}

export interface AppState {
  readonly file: CaseFile;
  /** Instant shown by the time tape, epoch ms. */
  readonly playhead: number;
  readonly playing: boolean;
  readonly selection: Selection | null;
  readonly bloom: BloomRequest | null;
}

type Listener<T> = (state: T, previous: T) => void;

/** Minimal observable state container. Updates are immutable replacements. */
export class Store<T> {
  private listeners = new Set<Listener<T>>();

  constructor(private state: T) {}

  get(): T {
    return this.state;
  }

  update(change: (state: T) => T): void {
    const previous = this.state;
    const next = change(previous);
    if (next === previous) return;
    this.state = next;
    for (const listener of this.listeners) listener(next, previous);
  }

  subscribe(listener: Listener<T>): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }
}

/** Replace one item in a readonly array by id. */
export function replaceById<Item extends { readonly id: string }>(
  items: readonly Item[],
  id: string,
  change: (item: Item) => Item,
): readonly Item[] {
  return items.map((item) => (item.id === id ? change(item) : item));
}
