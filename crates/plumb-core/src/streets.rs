//! Street routing: a compact undirected graph, Dijkstra, and crowd-aware edge weights.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use serde::Deserialize;

use crate::geo::distance;
use crate::geo::point_in_polygon;
use crate::geo::polygon_area;
use crate::model::CrowdZone;
use crate::model::LngLat;
use crate::physics::crowd_speed_factor;

/// Slowest a crowd can make someone, as a fraction of free speed; avoids infinite costs at jam
/// density.
const MIN_CROWD_FACTOR: f64 = 0.05;

/// On-disk street network written by `scripts/fetch-streets.ts`.
#[derive(Debug, Clone, Deserialize)]
pub struct RawStreetGraph {
	/// Flattened `[lngE6, latE6, …]`.
	pub nodes: Vec<i64>,
	/// Flattened undirected `[a, b, …]` node index pairs.
	pub edges: Vec<u32>,
}

/// Undirected street graph in compressed sparse row form.
#[derive(Debug, Clone)]
pub struct StreetGraph {
	positions: Vec<LngLat>,
	edge_a: Vec<u32>,
	edge_b: Vec<u32>,
	edge_length: Vec<f64>,
	offsets: Vec<u32>,
	neighbours: Vec<u32>,
}

/// Why a street graph could not be built.
#[derive(Debug, thiserror::Error)]
pub enum StreetsError {
	/// The JSON did not parse.
	#[error("street graph is not valid JSON: {0}")]
	Json(#[from] serde_json::Error),
	/// An edge points at a node that does not exist.
	#[error("street graph edge {edge} refers to missing node {node}")]
	MissingNode {
		/// Edge index.
		edge: usize,
		/// Node index.
		node: u32,
	},
	/// Node or edge arrays have odd lengths.
	#[error("street graph arrays must hold pairs")]
	Unpaired,
}

impl StreetGraph {
	/// Parses the on-disk JSON format.
	///
	/// # Errors
	///
	/// When the JSON is malformed or edges reference missing nodes.
	pub fn from_json(text: &str) -> Result<Self, StreetsError> {
		Self::build(&serde_json::from_str::<RawStreetGraph>(text)?)
	}

	/// Builds the CSR form, measuring every edge.
	///
	/// # Errors
	///
	/// When edges reference missing nodes or arrays are unpaired.
	pub fn build(raw: &RawStreetGraph) -> Result<Self, StreetsError> {
		if !raw.nodes.len().is_multiple_of(2) || !raw.edges.len().is_multiple_of(2) {
			return Err(StreetsError::Unpaired);
		}
		let positions: Vec<LngLat> = raw
			.nodes
			.as_chunks::<2>()
			.0
			.iter()
			.map(|&[lng, lat]| LngLat(lng as f64 / 1e6, lat as f64 / 1e6))
			.collect();
		let node_count = positions.len();
		let edge_count = raw.edges.len() / 2;
		let mut edge_a = Vec::with_capacity(edge_count);
		let mut edge_b = Vec::with_capacity(edge_count);
		let mut edge_length = Vec::with_capacity(edge_count);
		let mut degree = vec![0_u32; node_count + 1];
		for (edge, &[a, b]) in raw.edges.as_chunks::<2>().0.iter().enumerate() {
			for node in [a, b] {
				if node as usize >= node_count {
					return Err(StreetsError::MissingNode { edge, node });
				}
			}
			edge_a.push(a);
			edge_b.push(b);
			edge_length.push(distance(positions[a as usize], positions[b as usize]));
			degree[a as usize] += 1;
			degree[b as usize] += 1;
		}
		let mut offsets = vec![0_u32; node_count + 1];
		for n in 0..node_count {
			offsets[n + 1] = offsets[n] + degree[n];
		}
		let mut cursor = offsets[..node_count].to_vec();
		let mut neighbours = vec![0_u32; edge_count * 2];
		for e in 0..edge_count {
			for node in [edge_a[e], edge_b[e]] {
				neighbours[cursor[node as usize] as usize] = e as u32;
				cursor[node as usize] += 1;
			}
		}
		Ok(Self {
			positions,
			edge_a,
			edge_b,
			edge_length,
			offsets,
			neighbours,
		})
	}

	/// Number of nodes.
	pub fn node_count(&self) -> usize {
		self.positions.len()
	}

	/// Position of a node.
	pub fn position(&self, node: usize) -> LngLat {
		self.positions[node]
	}

	/// Physical length of every edge, metres.
	pub fn edge_lengths(&self) -> &[f64] {
		&self.edge_length
	}

	fn edge_midpoint(&self, edge: usize) -> LngLat {
		let a = self.positions[self.edge_a[edge] as usize];
		let b = self.positions[self.edge_b[edge] as usize];
		LngLat(
			f64::midpoint(a.lng(), b.lng()),
			f64::midpoint(a.lat(), b.lat()),
		)
	}

	/// Closest node to `point` (linear scan; ~0.1 ms for a city centre).
	pub fn nearest_node(&self, point: LngLat) -> usize {
		let cos_lat = point.lat().to_radians().cos();
		let mut best = 0;
		let mut best_score = f64::INFINITY;
		for (n, p) in self.positions.iter().enumerate() {
			let dx = (p.lng() - point.lng()) * cos_lat;
			let dy = p.lat() - point.lat();
			let score = dx * dx + dy * dy;
			if score < best_score {
				best_score = score;
				best = n;
			}
		}
		best
	}

	/// Dijkstra from `source` over `weights`, stopping once `target` settles or costs pass
	/// `limit`. Returns per-node cost and the edge used to reach it.
	pub fn shortest_paths(
		&self,
		source: usize,
		weights: &[f64],
		target: Option<usize>,
		limit: f64,
	) -> ShortestPathTree {
		let n = self.node_count();
		let mut cost = vec![f64::INFINITY; n];
		let mut via = vec![u32::MAX; n];
		let mut settled = vec![false; n];
		let mut heap = BinaryHeap::new();
		cost[source] = 0.0;
		heap.push(Entry {
			cost: 0.0,
			node: source,
		});
		while let Some(Entry { node, .. }) = heap.pop() {
			if settled[node] {
				continue;
			}
			settled[node] = true;
			if Some(node) == target || cost[node] > limit {
				break;
			}
			for i in self.offsets[node]..self.offsets[node + 1] {
				let edge = self.neighbours[i as usize] as usize;
				let next = if self.edge_a[edge] as usize == node {
					self.edge_b[edge] as usize
				} else {
					self.edge_a[edge] as usize
				};
				let candidate = cost[node] + weights[edge];
				if candidate < cost[next] {
					cost[next] = candidate;
					via[next] = edge as u32;
					heap.push(Entry {
						cost: candidate,
						node: next,
					});
				}
			}
		}
		ShortestPathTree { source, cost, via }
	}

	/// The route to `target` in a search tree, or `None` when unreachable.
	pub fn route_to(&self, tree: &ShortestPathTree, target: usize) -> Option<Route> {
		if !tree.cost[target].is_finite() {
			return None;
		}
		let mut nodes = vec![target];
		let mut length = 0.0;
		let mut node = target;
		while node != tree.source {
			let edge = tree.via[node] as usize;
			length += self.edge_length[edge];
			node = if self.edge_a[edge] as usize == node {
				self.edge_b[edge] as usize
			} else {
				self.edge_a[edge] as usize
			};
			nodes.push(node);
		}
		nodes.reverse();
		Some(Route {
			nodes,
			length,
			cost: tree.cost[target],
		})
	}
}

/// Min-heap entry. Ordering is reversed and ties broken by node for determinism.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Entry {
	cost: f64,
	node: usize,
}

impl Eq for Entry {}

impl Ord for Entry {
	fn cmp(&self, other: &Self) -> Ordering {
		other
			.cost
			.total_cmp(&self.cost)
			.then_with(|| other.node.cmp(&self.node))
	}
}

impl PartialOrd for Entry {
	fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
		Some(self.cmp(other))
	}
}

/// Result of a single-source search. Unreached nodes cost infinity.
#[derive(Debug, Clone)]
pub struct ShortestPathTree {
	source: usize,
	cost: Vec<f64>,
	via: Vec<u32>,
}

impl ShortestPathTree {
	/// Cost to reach each node.
	pub fn costs(&self) -> &[f64] {
		&self.cost
	}
}

/// A path through the graph.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
	/// Node indices from source to target.
	pub nodes: Vec<usize>,
	/// Physical length, metres.
	pub length: f64,
	/// Sum of search weights.
	pub cost: f64,
}

/// A crowd's effect on movement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrowdEffect {
	/// Zone area, m².
	pub area_m2: f64,
	/// People per m².
	pub density: f64,
	/// Fraction of free speed possible inside.
	pub speed_factor: f64,
}

/// Density and slow-down inside a crowd zone.
pub fn crowd_effect(zone: &CrowdZone) -> CrowdEffect {
	let area_m2 = polygon_area(&zone.polygon);
	let density = if area_m2 > 0.0 {
		zone.people / area_m2
	} else {
		0.0
	};
	CrowdEffect {
		area_m2,
		density,
		speed_factor: crowd_speed_factor(density),
	}
}

/// A street route between two arbitrary points.
#[derive(Debug, Clone, PartialEq)]
pub struct StreetRoute {
	/// From the start point, along the streets, to the end point.
	pub path: Vec<LngLat>,
	/// Physical length, metres.
	pub length: f64,
	/// Length stretched by crowds, metres of free-flow travel.
	pub effective_length: f64,
}

/// Routing over a street graph with crowd-stretched edge weights.
#[derive(Debug, Clone)]
pub struct Router {
	graph: StreetGraph,
	weights: Vec<f64>,
}

impl Router {
	/// A router whose edges inside `crowds` are stretched by the crowd slow-down.
	pub fn new(graph: StreetGraph, crowds: &[CrowdZone]) -> Self {
		let mut weights = graph.edge_length.clone();
		for zone in crowds {
			let effect = crowd_effect(zone);
			if effect.speed_factor >= 1.0 {
				continue;
			}
			let factor = effect.speed_factor.max(MIN_CROWD_FACTOR);
			for (e, weight) in weights.iter_mut().enumerate() {
				if point_in_polygon(graph.edge_midpoint(e), &zone.polygon) {
					*weight = graph.edge_length[e] / factor;
				}
			}
		}
		Self { graph, weights }
	}

	/// The underlying graph.
	pub fn graph(&self) -> &StreetGraph {
		&self.graph
	}

	/// The fastest street route from `from` to `to`, snapping both ends to the nearest node.
	/// Falls back to a straight line when the streets do not connect.
	pub fn route(&self, from: LngLat, to: LngLat) -> StreetRoute {
		let source = self.graph.nearest_node(from);
		let target = self.graph.nearest_node(to);
		let tree = self
			.graph
			.shortest_paths(source, &self.weights, Some(target), f64::INFINITY);
		let Some(route) = self.graph.route_to(&tree, target) else {
			let straight = distance(from, to);
			return StreetRoute {
				path: vec![from, to],
				length: straight,
				effective_length: straight,
			};
		};
		let approach =
			distance(from, self.graph.position(source)) + distance(self.graph.position(target), to);
		let mut path = Vec::with_capacity(route.nodes.len() + 2);
		path.push(from);
		path.extend(route.nodes.iter().map(|&n| self.graph.position(n)));
		path.push(to);
		StreetRoute {
			path,
			length: route.length + approach,
			effective_length: route.cost + approach,
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 0 ── 1 ── 2
	/// │         │
	/// 3 ─────── 4      5 (isolated)
	fn graph() -> StreetGraph {
		StreetGraph::build(&RawStreetGraph {
			nodes: vec![0, 1000, 1000, 1000, 2000, 1000, 0, 0, 2000, 0, 3000, 0],
			edges: vec![0, 1, 1, 2, 0, 3, 3, 4, 4, 2],
		})
		.unwrap()
	}

	#[test]
	fn routes_the_cheapest_way_and_reports_unreachable() {
		let g = graph();
		assert_eq!(g.nearest_node(LngLat(0.001_95, 0.000_02)), 4);
		let tree = g.shortest_paths(0, g.edge_lengths(), Some(2), f64::INFINITY);
		assert_eq!(g.route_to(&tree, 2).unwrap().nodes, vec![0, 1, 2]);
		let all = g.shortest_paths(0, g.edge_lengths(), None, f64::INFINITY);
		assert!(g.route_to(&all, 5).is_none());
	}

	#[test]
	fn rejects_edges_to_missing_nodes() {
		let error = StreetGraph::build(&RawStreetGraph {
			nodes: vec![0, 0],
			edges: vec![0, 7],
		})
		.unwrap_err();
		assert!(matches!(error, StreetsError::MissingNode { node: 7, .. }));
	}
}
