import React, { useState } from 'react';
import { Check, Sparkles, Trash2, X } from 'lucide-react';
import { DOMAIN_COLORS, EquipmentDetection } from '../types';

interface Props {
  detections: EquipmentDetection[];
  highlightedId: string | null;
  onClose: () => void;
  onApproved: (newAssetId: string) => void;
  onChanged: () => void;
}

export const DetectionReviewDrawer: React.FC<Props> = ({
  detections,
  highlightedId,
  onClose,
  onApproved,
  onChanged,
}) => {
  const [busyId, setBusyId] = useState<string | null>(null);
  const pending = detections.filter((d) => d.review_status === 'pending_review');
  const reviewed = detections.filter((d) => d.review_status !== 'pending_review');

  const approve = async (det: EquipmentDetection) => {
    setBusyId(det.id);
    try {
      const resp = await fetch(`/api/v1/twin/detections/${det.id}/approve`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          name: det.suggested_name,
          equipment_class: det.equipment_class,
          manufacturer: det.ocr_manufacturer,
          model_number: det.ocr_model_number,
          serial_number: det.ocr_serial_number,
        }),
      });
      if (resp.ok) {
        const minted = await resp.json();
        onApproved(minted.asset.id);
      }
    } finally {
      setBusyId(null);
    }
  };

  const reject = async (detId: string) => {
    setBusyId(detId);
    try {
      await fetch(`/api/v1/twin/detections/${detId}/reject`, { method: 'POST' });
      onChanged();
    } finally {
      setBusyId(null);
    }
  };

  return (
    <div style={{ display: 'flex', flexDirection: 'column', height: '100%', background: '#1d2021' }}>
      <div
        style={{
          padding: '14px 16px',
          borderBottom: '1px solid #3c3836',
          background: '#282828',
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
          <Sparkles size={16} color="#fabd2f" />
          <div>
            <div style={{ fontSize: 15, fontWeight: 700, color: '#fbf1c7' }}>AI Equipment Review Queue</div>
            <div style={{ fontSize: 11, color: '#a89984' }}>Approve pertinent equipment to mint clickable 3D `.glb` models</div>
          </div>
        </div>
        <button className="btn" onClick={onClose}>
          <X size={14} />
        </button>
      </div>

      <div style={{ flex: 1, overflowY: 'auto', padding: 14, display: 'flex', flexDirection: 'column', gap: 12 }}>
        {pending.length === 0 ? (
          <div className="card" style={{ textAlign: 'center', padding: 24, color: '#a89984', fontSize: 12 }}>
            No pending AI detections! Ingest a new `.scpkg` bundle via{' '}
            <span className="mono" style={{ color: '#fabd2f' }}>sentinel-twin ingest --backend gemini|ollama|mlx</span>.
          </div>
        ) : (
          pending.map((det) => {
            const accent = DOMAIN_COLORS[det.domain] || '#fabd2f';
            const isHi = highlightedId === det.id;
            return (
              <div
                key={det.id}
                className="card"
                style={{ borderColor: isHi ? '#fabd2f' : `${accent}66` }}
              >
                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 6, marginBottom: 6 }}>
                  <span className="pill mono" style={{ background: `${accent}24`, color: accent }}>
                    {det.equipment_class}
                  </span>
                  <span className="pill mono" style={{ background: '#3c3836', color: '#ebdbb2' }}>
                    {det.vision_backend} • {Math.round(det.confidence * 100)}%
                  </span>
                </div>

                <div style={{ fontSize: 14, fontWeight: 700, color: '#fbf1c7', marginBottom: 6 }}>
                  {det.suggested_name}
                </div>

                <div className="mono" style={{ fontSize: 11, color: '#a89984', display: 'flex', flexDirection: 'column', gap: 2, marginBottom: 10 }}>
                  {det.ocr_manufacturer && <div>OCR Make: <span style={{ color: '#ebdbb2' }}>{det.ocr_manufacturer}</span></div>}
                  {det.ocr_model_number && <div>OCR Model: <span style={{ color: '#ebdbb2' }}>{det.ocr_model_number}</span></div>}
                  {det.ocr_serial_number && <div>OCR Serial: <span style={{ color: '#ebdbb2' }}>{det.ocr_serial_number}</span></div>}
                  {det.review_notes && <div style={{ marginTop: 4 }}>{det.review_notes}</div>}
                </div>

                <div style={{ display: 'flex', gap: 8 }}>
                  <button
                    className="btn btn-green"
                    style={{ flex: 1, justifyContent: 'center' }}
                    disabled={busyId === det.id}
                    onClick={() => approve(det)}
                  >
                    <Check size={14} /> {busyId === det.id ? 'Minting 3D GLB...' : 'Approve & Mint 3D Model'}
                  </button>
                  <button
                    className="btn btn-danger"
                    disabled={busyId === det.id}
                    onClick={() => reject(det.id)}
                  >
                    <Trash2 size={14} />
                  </button>
                </div>
              </div>
            );
          })
        )}

        {reviewed.length > 0 && (
          <div style={{ marginTop: 8 }}>
            <div className="mono" style={{ fontSize: 11, color: '#a89984', marginBottom: 6 }}>
              RECENTLY REVIEWED ({reviewed.length})
            </div>
            {reviewed.map((det) => (
              <div
                key={det.id}
                style={{
                  padding: '8px 10px',
                  borderRadius: 10,
                  background: '#282828',
                  border: '1px solid #3c3836',
                  marginBottom: 6,
                  display: 'flex',
                  justifyContent: 'space-between',
                  alignItems: 'center',
                  fontSize: 12,
                }}
              >
                <span>{det.suggested_name}</span>
                <span
                  className="mono"
                  style={{
                    fontSize: 10,
                    fontWeight: 700,
                    color: det.review_status === 'approved' ? '#b8bb26' : '#fb4934',
                  }}
                >
                  {det.review_status.toUpperCase()}
                </span>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
};
