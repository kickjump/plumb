import { distance, type LngLat } from "./geo.ts";

/** On-disk street network written by `scripts/fetch-streets.ts`. */
export interface RawStreetGraph {
  readonly bbox: readonly [west: number, south: number, east: number, north: number];
  /** Flattened `[lngE6, latE6, ...]`. */
  readonly nodes: readonly number[];
  /** Flattened undirected `[a, b, ...]` node index pairs. */
  readonly edges: readonly number[];
}

/** Undirected street graph in compressed sparse row form. */
export interface StreetGraph {
  readonly nodeCount: number;
  readonly edgeCount: number;
  readonly lng: Float64Array;
  readonly lat: Float64Array;
  readonly edgeA: Int32Array;
  readonly edgeB: Int32Array;
  readonly edgeLength: Float64Array;
  /** `neighbours[offsets[n] .. offsets[n + 1]]` are the edges touching node `n`. */
  readonly offsets: Int32Array;
  readonly neighbours: Int32Array;
}

export function buildGraph(raw: RawStreetGraph): StreetGraph {
  const nodeCount = raw.nodes.length / 2;
  const edgeCount = raw.edges.length / 2;
  const lng = new Float64Array(nodeCount);
  const lat = new Float64Array(nodeCount);
  for (let n = 0; n < nodeCount; n++) {
    lng[n] = raw.nodes[2 * n]! / 1e6;
    lat[n] = raw.nodes[2 * n + 1]! / 1e6;
  }

  const edgeA = new Int32Array(edgeCount);
  const edgeB = new Int32Array(edgeCount);
  const edgeLength = new Float64Array(edgeCount);
  const degree = new Int32Array(nodeCount + 1);
  for (let e = 0; e < edgeCount; e++) {
    const a = raw.edges[2 * e]!;
    const b = raw.edges[2 * e + 1]!;
    edgeA[e] = a;
    edgeB[e] = b;
    edgeLength[e] = distance([lng[a]!, lat[a]!], [lng[b]!, lat[b]!]);
    degree[a]!++;
    degree[b]!++;
  }

  const offsets = new Int32Array(nodeCount + 1);
  for (let n = 0; n < nodeCount; n++) offsets[n + 1] = offsets[n]! + degree[n]!;
  const cursor = offsets.slice(0, nodeCount);
  const neighbours = new Int32Array(edgeCount * 2);
  for (let e = 0; e < edgeCount; e++) {
    neighbours[cursor[edgeA[e]!]!++] = e;
    neighbours[cursor[edgeB[e]!]!++] = e;
  }

  return { nodeCount, edgeCount, lng, lat, edgeA, edgeB, edgeLength, offsets, neighbours };
}

export function nodePosition(graph: StreetGraph, node: number): LngLat {
  return [graph.lng[node]!, graph.lat[node]!];
}

export function edgeMidpoint(graph: StreetGraph, edge: number): LngLat {
  const a = graph.edgeA[edge]!;
  const b = graph.edgeB[edge]!;
  return [(graph.lng[a]! + graph.lng[b]!) / 2, (graph.lat[a]! + graph.lat[b]!) / 2];
}

/** Closest graph node to `point`. A linear scan is ~0.1 ms for a city centre. */
export function nearestNode(graph: StreetGraph, point: LngLat): number {
  const cosLat = Math.cos((point[1] * Math.PI) / 180);
  let best = -1;
  let bestScore = Number.POSITIVE_INFINITY;
  for (let n = 0; n < graph.nodeCount; n++) {
    const dx = (graph.lng[n]! - point[0]) * cosLat;
    const dy = graph.lat[n]! - point[1];
    const score = dx * dx + dy * dy;
    if (score < bestScore) {
      bestScore = score;
      best = n;
    }
  }
  return best;
}

/** Result of a single-source shortest path search. Unreached nodes have infinite cost. */
export interface ShortestPathTree {
  readonly source: number;
  readonly cost: Float64Array;
  /** Edge used to reach each node, or -1. */
  readonly via: Int32Array;
}

/**
 * Dijkstra over `weights` (one non-negative cost per edge). Stops early once
 * `target` is settled, or once costs exceed `limit`.
 */
export function shortestPaths(
  graph: StreetGraph,
  source: number,
  weights: Float64Array,
  options: { target?: number; limit?: number } = {},
): ShortestPathTree {
  const { target = -1, limit = Number.POSITIVE_INFINITY } = options;
  const cost = new Float64Array(graph.nodeCount).fill(Number.POSITIVE_INFINITY);
  const via = new Int32Array(graph.nodeCount).fill(-1);
  const settled = new Uint8Array(graph.nodeCount);
  const heap = new MinHeap();
  cost[source] = 0;
  heap.push(source, 0);

  while (heap.size > 0) {
    const node = heap.pop();
    if (settled[node]) continue;
    settled[node] = 1;
    if (node === target || cost[node]! > limit) break;
    for (let i = graph.offsets[node]!; i < graph.offsets[node + 1]!; i++) {
      const edge = graph.neighbours[i]!;
      const next = graph.edgeA[edge] === node ? graph.edgeB[edge]! : graph.edgeA[edge]!;
      const candidate = cost[node]! + weights[edge]!;
      if (candidate < cost[next]!) {
        cost[next] = candidate;
        via[next] = edge;
        heap.push(next, candidate);
      }
    }
  }
  return { source, cost, via };
}

export interface Route {
  /** Node indices from source to target. */
  readonly nodes: readonly number[];
  readonly edges: readonly number[];
  /** Physical length in metres. */
  readonly length: number;
  /** Sum of the search weights along the route. */
  readonly cost: number;
}

export function routeTo(graph: StreetGraph, tree: ShortestPathTree, target: number): Route | undefined {
  if (!Number.isFinite(tree.cost[target]!)) return undefined;
  const nodes = [target];
  const edges: number[] = [];
  let length = 0;
  let node = target;
  while (node !== tree.source) {
    const edge = tree.via[node]!;
    edges.push(edge);
    length += graph.edgeLength[edge]!;
    node = graph.edgeA[edge] === node ? graph.edgeB[edge]! : graph.edgeA[edge]!;
    nodes.push(node);
  }
  return { nodes: nodes.reverse(), edges: edges.reverse(), length, cost: tree.cost[target]! };
}

/** Binary min-heap of node indices keyed by cost, allowing duplicate entries (lazy deletion). */
class MinHeap {
  private nodes: number[] = [];
  private keys: number[] = [];

  get size(): number {
    return this.nodes.length;
  }

  push(node: number, key: number): void {
    const { nodes, keys } = this;
    let i = nodes.length;
    nodes.push(node);
    keys.push(key);
    while (i > 0) {
      const parent = (i - 1) >> 1;
      if (keys[parent]! <= key) break;
      nodes[i] = nodes[parent]!;
      keys[i] = keys[parent]!;
      i = parent;
    }
    nodes[i] = node;
    keys[i] = key;
  }

  pop(): number {
    const { nodes, keys } = this;
    const top = nodes[0]!;
    const lastNode = nodes.pop()!;
    const lastKey = keys.pop()!;
    if (nodes.length === 0) return top;
    let i = 0;
    const half = nodes.length >> 1;
    while (i < half) {
      let child = 2 * i + 1;
      const right = child + 1;
      if (right < nodes.length && keys[right]! < keys[child]!) child = right;
      if (keys[child]! >= lastKey) break;
      nodes[i] = nodes[child]!;
      keys[i] = keys[child]!;
      i = child;
    }
    nodes[i] = lastNode;
    keys[i] = lastKey;
    return top;
  }
}
