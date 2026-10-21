import { describe, expect, it } from "vitest";
import { buildGraph, nearestNode, routeTo, shortestPaths, type RawStreetGraph } from "../src/graph.ts";

/**
 *   0 ── 1 ── 2
 *   │         │
 *   3 ─────── 4      5 (isolated)
 */
const RAW: RawStreetGraph = {
  bbox: [0, 0, 0.003, 0.002],
  nodes: [0, 1000, 1000, 1000, 2000, 1000, 0, 0, 2000, 0, 3000, 0].map((v) => v),
  edges: [0, 1, 1, 2, 0, 3, 3, 4, 4, 2],
};

describe("street graph", () => {
  const graph = buildGraph(RAW);

  it("builds adjacency for every edge end", () => {
    expect(graph.nodeCount).toBe(6);
    expect(graph.edgeCount).toBe(5);
    expect(graph.offsets[1]! - graph.offsets[0]!).toBe(2);
    expect(graph.offsets[6]! - graph.offsets[5]!).toBe(0);
  });

  it("finds the nearest node", () => {
    expect(nearestNode(graph, [0.00195, 0.00002])).toBe(4);
  });

  it("routes along the cheapest path", () => {
    const tree = shortestPaths(graph, 0, graph.edgeLength, { target: 2 });
    const route = routeTo(graph, tree, 2)!;
    expect(route.nodes).toEqual([0, 1, 2]);
    expect(route.length).toBeCloseTo(graph.edgeLength[0]! + graph.edgeLength[1]!, 6);
  });

  it("respects weights, so a congested street is avoided", () => {
    const weights = new Float64Array(graph.edgeLength);
    weights[0] = weights[0]! * 20;
    const route = routeTo(graph, shortestPaths(graph, 0, weights, { target: 2 }), 2)!;
    expect(route.nodes).toEqual([0, 3, 4, 2]);
  });

  it("reports unreachable nodes", () => {
    expect(routeTo(graph, shortestPaths(graph, 0, graph.edgeLength), 5)).toBeUndefined();
  });

  it("stops expanding past a cost limit", () => {
    const tree = shortestPaths(graph, 0, graph.edgeLength, { limit: graph.edgeLength[0]! * 0.5 });
    expect(Number.isFinite(tree.cost[4]!)).toBe(false);
  });
});
