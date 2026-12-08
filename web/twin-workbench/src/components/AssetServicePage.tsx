import React, { useState } from 'react';
import {
  ArrowDownLeft,
  ArrowUpRight,
  Box,
  CheckCircle2,
  Cpu,
  Edit3,
  Plus,
  Wrench,
  X,
} from 'lucide-react';
import { AssetServicePageResponse, DOMAIN_COLORS } from '../types';

interface Props {
  data: AssetServicePageResponse;
  onClose: () => void;
  onJumpToAsset: (assetId: string) => void;
  onRefresh: () => void;
}

export const AssetServicePage: React.FC<Props> = ({
  data,
  onClose,
  onJumpToAsset,
  onRefresh,
}) => {
  const { asset, specs, provenance, room, model_3d, device_binding, connections, parts, maintenance } = data;
  const accent = DOMAIN_COLORS[asset.asset_category] || '#fe8019';

  const [showAddMaint, setShowAddMaint] = useState(false);
  const [maintSummary, setMaintSummary] = useState('');
  const [maintType, setMaintType] = useState('preventive');
  const [maintCost, setMaintCost] = useState('');
  const [maintNextDue, setMaintNextDue] = useState('');

  const [showAddPart, setShowAddPart] = useState(false);
  const [partRole, setPartRole] = useState('air_filter');
  const [partName, setPartName] = useState('');
  const [partNumber, setPartNumber] = useState('');
  const [partInterval, setPartInterval] = useState('180');

  const [editing, setEditing] = useState(false);
  const [editMfr, setEditMfr] = useState(asset.manufacturer || '');
  const [editModel, setEditModel] = useState(asset.model_number || '');
  const [editSerial, setEditSerial] = useState(asset.serial_number || '');

  const submitMaintenance = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!maintSummary.trim()) return;
    await fetch(`/api/v1/twin/assets/${asset.id}/maintenance`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        performed_at: new Date().toISOString().slice(0, 10),
        maintenance_type: maintType,
        summary: maintSummary.trim(),
        performed_by: 'Homeowner',
        cost_usd: maintCost ? parseFloat(maintCost) : null,
        next_due_date: maintNextDue || null,
      }),
    });
    setMaintSummary('');
    setMaintCost('');
    setMaintNextDue('');
    setShowAddMaint(false);
    onRefresh();
  };

  const submitPart = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!partName.trim()) return;
    await fetch(`/api/v1/twin/assets/${asset.id}/parts`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        part_role: partRole,
        part_name: partName.trim(),
        part_number: partNumber.trim() || null,
        replacement_interval_days: partInterval ? parseInt(partInterval, 10) : null,
      }),
    });
    setPartName('');
    setPartNumber('');
    setShowAddPart(false);
    onRefresh();
  };

  const saveEdit = async () => {
    await fetch(`/api/v1/twin/assets/${asset.id}`, {
      method: 'PATCH',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        manufacturer: editMfr || null,
        model_number: editModel || null,
        serial_number: editSerial || null,
      }),
    });
    setEditing(false);
    onRefresh();
  };

  return (
    <div style={{ display: 'flex', flexDirection: 'column', height: '100%', background: '#1d2021' }}>
      {/* Header */}
      <div
        style={{
          padding: '14px 16px',
          borderBottom: '1px solid #3c3836',
          background: '#282828',
          display: 'flex',
          alignItems: 'flex-start',
          justifyContent: 'space-between',
          gap: 12,
        }}
      >
        <div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 6, flexWrap: 'wrap', marginBottom: 6 }}>
            <span
              className="pill mono"
              style={{ background: `${accent}26`, color: accent, border: `1px solid ${accent}66` }}
            >
              {asset.asset_category.toUpperCase()}
            </span>
            <span
              className="pill mono"
              style={{ background: '#b8bb2624', color: '#b8bb26', border: '1px solid #b8bb2655' }}
            >
              <CheckCircle2 size={11} /> {provenance.verification_tier.toUpperCase()}
              {provenance.estimated_accuracy_mm ? ` ±${provenance.estimated_accuracy_mm}mm` : ''}
            </span>
            {device_binding && (
              <span
                className="pill mono"
                style={{ background: '#8ec07c24', color: '#8ec07c', border: '1px solid #8ec07c55' }}
              >
                <Cpu size={11} /> {device_binding.sentinel_device_id}
              </span>
            )}
          </div>
          <h2 style={{ margin: 0, fontSize: 17, color: '#fbf1c7' }}>{asset.name}</h2>
          <div className="mono" style={{ fontSize: 11, color: '#a89984', marginTop: 3 }}>
            {model_3d?.service_route || `/twin/assets/${asset.id}`} • {room?.name || 'Unassigned Room'}
          </div>
        </div>
        <button className="btn" onClick={onClose} title="Close Service Page">
          <X size={14} />
        </button>
      </div>

      {/* Scrollable Service Page Body */}
      <div style={{ flex: 1, overflowY: 'auto', padding: 14, display: 'flex', flexDirection: 'column', gap: 12 }}>
        {/* Identity & Nameplate */}
        <div className="card">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 10 }}>
            <strong style={{ fontSize: 12, color: '#fabd2f', letterSpacing: '0.04em' }}>
              EQUIPMENT IDENTITY & NAMEPLATE
            </strong>
            <button className="btn" style={{ padding: '4px 8px' }} onClick={() => setEditing(!editing)}>
              <Edit3 size={12} /> {editing ? 'Cancel' : 'Edit'}
            </button>
          </div>

          {editing ? (
            <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
              <input className="input" placeholder="Manufacturer" value={editMfr} onChange={(e) => setEditMfr(e.target.value)} />
              <input className="input" placeholder="Model Number" value={editModel} onChange={(e) => setEditModel(e.target.value)} />
              <input className="input" placeholder="Serial Number" value={editSerial} onChange={(e) => setEditSerial(e.target.value)} />
              <button className="btn btn-primary" onClick={saveEdit}>Save Identity</button>
            </div>
          ) : (
            <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 8, fontSize: 12 }}>
              <KV label="Manufacturer" value={asset.manufacturer || '—'} />
              <KV label="Model #" value={asset.model_number || '—'} mono />
              <KV label="Serial #" value={asset.serial_number || '—'} mono />
              <KV label="Install Date" value={asset.install_date || '—'} mono />
              <KV label="Warranty Exp" value={asset.warranty_expires || '—'} mono />
              <KV label="Lifespan" value={asset.expected_lifespan_years ? `${asset.expected_lifespan_years} yrs` : '—'} />
            </div>
          )}
        </div>

        {/* Measured 3D Model Geometry */}
        {model_3d && (
          <div className="card">
            <div style={{ display: 'flex', alignItems: 'center', gap: 6, marginBottom: 8, color: '#8ec07c', fontSize: 12, fontWeight: 700 }}>
              <Box size={14} /> PHYSICAL 3D MODEL IN SPACE
            </div>
            <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 8, fontSize: 12 }}>
              <KV
                label="Measured W × D × H"
                value={`${model_3d.size_x.toFixed(2)} × ${model_3d.size_y.toFixed(2)} × ${model_3d.size_z.toFixed(2)} m`}
                mono
              />
              <KV label="Model Tier" value={model_3d.model_tier} mono />
              <KV
                label="Building XYZ"
                value={`(${model_3d.center_x.toFixed(2)}, ${model_3d.center_y.toFixed(2)}, ${model_3d.center_z.toFixed(2)})`}
                mono
              />
              <KV label="Mount / Yaw" value={`${model_3d.mount_type} (${model_3d.yaw_deg.toFixed(0)}°)`} mono />
            </div>
          </div>
        )}

        {/* Technical Specifications */}
        {Object.keys(specs).length > 0 && (
          <div className="card">
            <strong style={{ fontSize: 12, color: '#fe8019', letterSpacing: '0.04em', display: 'block', marginBottom: 8 }}>
              ENGINEERING SPECIFICATIONS
            </strong>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
              {Object.entries(specs).map(([k, v]) => (
                <div key={k} style={{ display: 'flex', justifyContent: 'space-between', gap: 10, fontSize: 12, borderBottom: '1px solid #3c3836', paddingBottom: 5 }}>
                  <span className="mono" style={{ color: '#a89984' }}>{k}</span>
                  <span className="mono" style={{ color: '#fbf1c7', textAlign: 'right', maxWidth: '62%' }}>
                    {typeof v === 'object' ? JSON.stringify(v) : String(v)}
                  </span>
                </div>
              ))}
            </div>
          </div>
        )}

        {/* System Topology Connections */}
        <div className="card">
          <strong style={{ fontSize: 12, color: '#83a598', letterSpacing: '0.04em', display: 'block', marginBottom: 8 }}>
            INFRASTRUCTURE CONNECTIONS ({connections.length})
          </strong>
          {connections.length === 0 ? (
            <div style={{ fontSize: 12, color: '#a89984' }}>No electrical, plumbing, or network graph links recorded yet.</div>
          ) : (
            <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
              {connections.map((c) => {
                const col = DOMAIN_COLORS[c.domain] || '#ebdbb2';
                return (
                  <button
                    key={c.edge_id}
                    onClick={() => c.peer_asset_id && onJumpToAsset(c.peer_asset_id)}
                    style={{
                      display: 'flex',
                      alignItems: 'center',
                      justifyContent: 'space-between',
                      padding: '8px 10px',
                      borderRadius: 10,
                      border: `1px solid ${col}44`,
                      background: '#1d2021',
                      color: '#ebdbb2',
                      cursor: c.peer_asset_id ? 'pointer' : 'default',
                      textAlign: 'left',
                    }}
                  >
                    <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                      {c.direction === 'upstream' ? (
                        <ArrowDownLeft size={14} color={col} />
                      ) : (
                        <ArrowUpRight size={14} color={col} />
                      )}
                      <div>
                        <div style={{ fontSize: 12, fontWeight: 700 }}>{c.peer_label}</div>
                        <div className="mono" style={{ fontSize: 10, color: '#a89984' }}>
                          {c.direction.toUpperCase()} • {c.edge_type} ({c.verification_tier})
                        </div>
                      </div>
                    </div>
                    {c.peer_asset_id && <span style={{ fontSize: 11, color: col, fontWeight: 700 }}>Open →</span>}
                  </button>
                );
              })}
            </div>
          )}
        </div>

        {/* Consumables & Replacement Parts */}
        <div className="card">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 8 }}>
            <strong style={{ fontSize: 12, color: '#d3869b', letterSpacing: '0.04em' }}>
              CONSUMABLES & REPLACEMENT PARTS ({parts.length})
            </strong>
            <button className="btn" style={{ padding: '4px 8px' }} onClick={() => setShowAddPart(!showAddPart)}>
              <Plus size={12} /> Add Part
            </button>
          </div>

          {showAddPart && (
            <form onSubmit={submitPart} style={{ display: 'flex', flexDirection: 'column', gap: 6, marginBottom: 10, padding: 10, background: '#1d2021', borderRadius: 10 }}>
              <input className="input" placeholder="Part name (e.g. 20x25x4 MERV 13 Filter)" value={partName} onChange={(e) => setPartName(e.target.value)} required />
              <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 6 }}>
                <input className="input" placeholder="Role (air_filter, anode_rod...)" value={partRole} onChange={(e) => setPartRole(e.target.value)} />
                <input className="input" placeholder="Part # / SKU" value={partNumber} onChange={(e) => setPartNumber(e.target.value)} />
              </div>
              <input className="input" placeholder="Replace every N days (e.g. 180)" value={partInterval} onChange={(e) => setPartInterval(e.target.value)} />
              <button type="submit" className="btn btn-primary">Save Part</button>
            </form>
          )}

          {parts.length === 0 ? (
            <div style={{ fontSize: 12, color: '#a89984' }}>No filters, anode rods, or replacement SKUs logged yet.</div>
          ) : (
            <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
              {parts.map((p) => (
                <div key={p.id} style={{ padding: 10, borderRadius: 10, background: '#1d2021', border: '1px solid #3c3836' }}>
                  <div style={{ fontSize: 12, fontWeight: 700, color: '#fbf1c7' }}>{p.part_name}</div>
                  <div className="mono" style={{ fontSize: 11, color: '#d3869b', marginTop: 2 }}>
                    SKU: {p.part_number || '—'} {p.replacement_interval_days ? `• Every ${p.replacement_interval_days}d` : ''}
                    {p.next_due_at ? ` • Due ${p.next_due_at}` : ''}
                  </div>
                  {p.notes && <div style={{ fontSize: 11, color: '#a89984', marginTop: 4 }}>{p.notes}</div>}
                </div>
              ))}
            </div>
          )}
        </div>

        {/* Maintenance & Service Log */}
        <div className="card">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 8 }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 6, color: '#b8bb26', fontSize: 12, fontWeight: 700 }}>
              <Wrench size={14} /> SERVICE & MAINTENANCE LOG ({maintenance.length})
            </div>
            <button className="btn" style={{ padding: '4px 8px' }} onClick={() => setShowAddMaint(!showAddMaint)}>
              <Plus size={12} /> Log Service
            </button>
          </div>

          {showAddMaint && (
            <form onSubmit={submitMaintenance} style={{ display: 'flex', flexDirection: 'column', gap: 6, marginBottom: 10, padding: 10, background: '#1d2021', borderRadius: 10 }}>
              <select className="input" value={maintType} onChange={(e) => setMaintType(e.target.value)}>
                <option value="preventive">Preventive</option>
                <option value="inspection">Inspection</option>
                <option value="repair">Repair</option>
                <option value="replacement">Replacement</option>
                <option value="cleaning">Cleaning</option>
              </select>
              <input className="input" placeholder="What was done?" value={maintSummary} onChange={(e) => setMaintSummary(e.target.value)} required />
              <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 6 }}>
                <input className="input" placeholder="Cost USD (optional)" value={maintCost} onChange={(e) => setMaintCost(e.target.value)} />
                <input className="input" placeholder="Next due YYYY-MM-DD" value={maintNextDue} onChange={(e) => setMaintNextDue(e.target.value)} />
              </div>
              <button type="submit" className="btn btn-green">Save Service Record</button>
            </form>
          )}

          {maintenance.length === 0 ? (
            <div style={{ fontSize: 12, color: '#a89984' }}>No maintenance records logged yet.</div>
          ) : (
            <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
              {maintenance.map((m) => (
                <div key={m.id} style={{ padding: 10, borderRadius: 10, background: '#1d2021', border: '1px solid #3c3836' }}>
                  <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: 11 }}>
                    <span className="mono" style={{ color: '#b8bb26', fontWeight: 700 }}>{m.performed_at} • {m.maintenance_type.toUpperCase()}</span>
                    {m.cost_usd !== null && <span className="mono" style={{ color: '#fabd2f' }}>${m.cost_usd.toFixed(2)}</span>}
                  </div>
                  <div style={{ fontSize: 12, color: '#fbf1c7', marginTop: 4 }}>{m.summary}</div>
                  {m.next_due_date && (
                    <div className="mono" style={{ fontSize: 10, color: '#a89984', marginTop: 3 }}>Next due: {m.next_due_date}</div>
                  )}
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};

const KV: React.FC<{ label: string; value: string; mono?: boolean }> = ({ label, value, mono }) => (
  <div>
    <div style={{ fontSize: 10, color: '#a89984', textTransform: 'uppercase', letterSpacing: '0.03em' }}>{label}</div>
    <div className={mono ? 'mono' : ''} style={{ color: '#fbf1c7', fontWeight: 600, marginTop: 2, wordBreak: 'break-word' }}>
      {value}
    </div>
  </div>
);
