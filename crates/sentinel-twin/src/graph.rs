use std::collections::{HashMap, HashSet, VecDeque};

use diesel::prelude::*;
use diesel::sqlite::SqliteConnection;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::db::now_utc;
use crate::models::{Equipment3DModel, SystemEdge, SystemNode};
use crate::schema::{equipment_3d_models, system_edges, system_nodes};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlastRadiusNode {
    pub node_id: String,
    pub label: String,
    pub domain: String,
    pub node_type: String,
    pub physical_asset_id: Option<String>,
    pub backup_power_protected: bool,
    pub status: String, // "offline" | "backup_online" | "isolated" | "affected"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutageSimulationReport {
    pub backup_generator_active: bool,
    pub offline_nodes: Vec<BlastRadiusNode>,
    pub protected_nodes: Vec<BlastRadiusNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValveBlastRadiusReport {
    pub valve_node_id: String,
    pub valve_label: String,
    pub isolated_downstream: Vec<BlastRadiusNode>,
}

/// Simulates a grid power outage across the Diesel/SQLite `system_nodes` + `system_edges` graph.
/// When `backup_active == true`, nodes flagged `backup_power_protected == 1` (e.g., UPS-backed
/// network rack, battery-backup sump pump, transfer-switch circuits) remain ONLINE!
pub fn simulate_power_outage(
    conn: &mut SqliteConnection,
    backup_active: bool,
) -> Result<OutageSimulationReport, String> {
    let nodes: Vec<SystemNode> = system_nodes::table
        .select(SystemNode::as_select())
        .load(conn)
        .map_err(|e| format!("load system_nodes: {e}"))?;
    let edges: Vec<SystemEdge> = system_edges::table
        .filter(system_edges::edge_type.eq_any(["powers", "feeds_breaker", "switches", "uplinks_to"]))
        .select(SystemEdge::as_select())
        .load(conn)
        .map_err(|e| format!("load system_edges: {e}"))?;

    let node_map: HashMap<String, &SystemNode> =
        nodes.iter().map(|n| (n.id.clone(), n)).collect();
    let mut adj: HashMap<String, Vec<String>> = HashMap::new();
    for e in &edges {
        adj.entry(e.source_node_id.clone())
            .or_default()
            .push(e.target_node_id.clone());
    }

    // Start BFS from root electrical sources (grid_feed / electrical_panel / panel)
    let mut queue: VecDeque<String> = VecDeque::new();
    let mut visited: HashSet<String> = HashSet::new();
    for n in &nodes {
        if matches!(
            n.node_type.as_str(),
            "grid_feed" | "electrical_panel" | "panel"
        ) {
            queue.push_back(n.id.clone());
            visited.insert(n.id.clone());
        }
    }

    let mut offline = Vec::new();
    let mut protected = Vec::new();

    while let Some(cur_id) = queue.pop_front() {
        let Some(node) = node_map.get(&cur_id) else {
            continue;
        };
        let is_backed = node.backup_power_protected == 1;
        if backup_active && is_backed {
            protected.push(BlastRadiusNode {
                node_id: node.id.clone(),
                label: node.label.clone(),
                domain: node.domain.clone(),
                node_type: node.node_type.clone(),
                physical_asset_id: node.physical_asset_id.clone(),
                backup_power_protected: true,
                status: "backup_online".into(),
            });
            // Protected subtree stays powered (e.g., PoE camera fed by UPS-backed network switch!)
            if let Some(children) = adj.get(&cur_id) {
                for ch in children {
                    if visited.insert(ch.clone()) {
                        if let Some(cn) = node_map.get(ch) {
                            protected.push(BlastRadiusNode {
                                node_id: cn.id.clone(),
                                label: cn.label.clone(),
                                domain: cn.domain.clone(),
                                node_type: cn.node_type.clone(),
                                physical_asset_id: cn.physical_asset_id.clone(),
                                backup_power_protected: true,
                                status: "backup_online".into(),
                            });
                        }
                    }
                }
            }
            continue;
        }

        offline.push(BlastRadiusNode {
            node_id: node.id.clone(),
            label: node.label.clone(),
            domain: node.domain.clone(),
            node_type: node.node_type.clone(),
            physical_asset_id: node.physical_asset_id.clone(),
            backup_power_protected: is_backed,
            status: "offline".into(),
        });

        if let Some(children) = adj.get(&cur_id) {
            for ch in children {
                if visited.insert(ch.clone()) {
                    queue.push_back(ch.clone());
                }
            }
        }
    }

    Ok(OutageSimulationReport {
        backup_generator_active: backup_active,
        offline_nodes: offline,
        protected_nodes: protected,
    })
}

/// Traces every downstream fixture/asset isolated when a given plumbing shutoff valve is closed.
pub fn trace_shutoff_valve_blast_radius(
    conn: &mut SqliteConnection,
    valve_node_or_asset_id: &str,
) -> Result<ValveBlastRadiusReport, String> {
    let nodes: Vec<SystemNode> = system_nodes::table
        .select(SystemNode::as_select())
        .load(conn)
        .map_err(|e| format!("load nodes: {e}"))?;
    let edges: Vec<SystemEdge> = system_edges::table
        .filter(system_edges::domain.eq_any(["plumbing", "site"]))
        .select(SystemEdge::as_select())
        .load(conn)
        .map_err(|e| format!("load plumbing edges: {e}"))?;

    let start_node = nodes
        .iter()
        .find(|n| {
            n.id == valve_node_or_asset_id
                || n.physical_asset_id.as_deref() == Some(valve_node_or_asset_id)
        })
        .ok_or_else(|| format!("valve node '{valve_node_or_asset_id}' not found"))?;

    let node_map: HashMap<String, &SystemNode> =
        nodes.iter().map(|n| (n.id.clone(), n)).collect();
    let mut adj: HashMap<String, Vec<String>> = HashMap::new();
    for e in &edges {
        adj.entry(e.source_node_id.clone())
            .or_default()
            .push(e.target_node_id.clone());
    }

    let mut queue = VecDeque::new();
    let mut visited = HashSet::new();
    queue.push_back(start_node.id.clone());
    visited.insert(start_node.id.clone());

    let mut isolated = Vec::new();
    while let Some(cur) = queue.pop_front() {
        if let Some(children) = adj.get(&cur) {
            for ch in children {
                if visited.insert(ch.clone()) {
                    if let Some(cn) = node_map.get(ch) {
                        isolated.push(BlastRadiusNode {
                            node_id: cn.id.clone(),
                            label: cn.label.clone(),
                            domain: cn.domain.clone(),
                            node_type: cn.node_type.clone(),
                            physical_asset_id: cn.physical_asset_id.clone(),
                            backup_power_protected: cn.backup_power_protected == 1,
                            status: "isolated".into(),
                        });
                    }
                    queue.push_back(ch.clone());
                }
            }
        }
    }

    Ok(ValveBlastRadiusReport {
        valve_node_id: start_node.id.clone(),
        valve_label: start_node.label.clone(),
        isolated_downstream: isolated,
    })
}

#[derive(Debug, Deserialize)]
pub struct CreateSystemRouteInput {
    pub source_asset_id: String,
    pub target_asset_id: String,
    pub domain: String,
    pub edge_type: String,
    pub label_notes: Option<String>,
    /// Ceiling/trench routing elevation in Building Z-up meters (auto-derived per floor/underground if omitted)
    pub route_ceiling_z: Option<f64>,
    /// Optional explicit 3D Building Z-up waypoints for underground utility runs or multi-floor risers
    #[serde(default)]
    pub waypoints: Option<Vec<[f64; 3]>>,
}

/// Connects two physical equipment assets with an automatic orthogonal 3D wall/ceiling/trench routing
/// polyline (`system_edges`), immediately visible in both GPUI Studio and Three.js!
pub fn create_orthogonal_system_route(
    conn: &mut SqliteConnection,
    input: CreateSystemRouteInput,
) -> Result<SystemEdge, String> {
    let src_node: SystemNode = system_nodes::table
        .filter(system_nodes::physical_asset_id.eq(&input.source_asset_id))
        .select(SystemNode::as_select())
        .first(conn)
        .map_err(|e| format!("source asset '{}' has no system_node: {e}", input.source_asset_id))?;

    let dst_node: SystemNode = system_nodes::table
        .filter(system_nodes::physical_asset_id.eq(&input.target_asset_id))
        .select(SystemNode::as_select())
        .first(conn)
        .map_err(|e| format!("target asset '{}' has no system_node: {e}", input.target_asset_id))?;

    let src_mdl: Equipment3DModel = equipment_3d_models::table
        .filter(equipment_3d_models::physical_asset_id.eq(&input.source_asset_id))
        .select(Equipment3DModel::as_select())
        .first(conn)
        .map_err(|e| format!("source 3D model missing: {e}"))?;

    let dst_mdl: Equipment3DModel = equipment_3d_models::table
        .filter(equipment_3d_models::physical_asset_id.eq(&input.target_asset_id))
        .select(Equipment3DModel::as_select())
        .first(conn)
        .map_err(|e| format!("target 3D model missing: {e}"))?;

    let polyline = if let Some(pts) = input.waypoints.filter(|v| v.len() >= 2) {
        pts
    } else {
        let is_underground = input.domain == "site"
            || src_mdl.mount_type == "underground"
            || dst_mdl.mount_type == "underground"
            || matches!(
                input.edge_type.as_str(),
                "drains_to" | "septic_discharge" | "well_supply"
            );
        let route_z = input.route_ceiling_z.unwrap_or_else(|| {
            if is_underground {
                src_mdl.center_z.min(dst_mdl.center_z).min(-0.85)
            } else {
                let top = (src_mdl.center_z + src_mdl.size_z * 0.5)
                    .max(dst_mdl.center_z + dst_mdl.size_z * 0.5);
                // Route cleanly in the joist/ceiling bay above the higher asset
                if top < 2.6 {
                    2.68_f64.max(top + 0.18)
                } else {
                    top + 0.45
                }
            }
        });
        let z_off = if is_underground { 0.0 } else { 0.45 };
        let p_start = [src_mdl.center_x, src_mdl.center_y, src_mdl.center_z + src_mdl.size_z * z_off];
        let p_up_src = [src_mdl.center_x, src_mdl.center_y, route_z];
        let p_elbow = [dst_mdl.center_x, src_mdl.center_y, route_z];
        let p_up_dst = [dst_mdl.center_x, dst_mdl.center_y, route_z];
        let p_end = [dst_mdl.center_x, dst_mdl.center_y, dst_mdl.center_z + dst_mdl.size_z * z_off];
        vec![p_start, p_up_src, p_elbow, p_up_dst, p_end]
    };

    let edge = SystemEdge {
        id: format!("edge_{}", &uuid::Uuid::new_v4().to_string()[..8]),
        domain: input.domain,
        edge_type: input.edge_type,
        source_node_id: src_node.id,
        target_node_id: dst_node.id,
        routing_polyline_json: Some(serde_json::to_string(&polyline).unwrap()),
        provenance_id: src_node.provenance_id,
        properties_json: json!({ "notes": input.label_notes }).to_string(),
        created_at: now_utc(),
    };

    diesel::insert_into(system_edges::table)
        .values(&edge)
        .execute(conn)
        .map_err(|e| format!("insert system_edge: {e}"))?;

    Ok(edge)
}
