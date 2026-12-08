import React, { useCallback, useEffect, useState } from 'react';
import { Box, Eye, Layers, Network, RefreshCw, Sparkles } from 'lucide-react';
import {
  AssetServicePageResponse,
  DOMAIN_COLORS,
  EquipmentDetection,
  TwinSceneResponse,
} from './types';
import { TwinViewport3D } from './components/TwinViewport3D';
import { AssetServicePage } from './components/AssetServicePage';
import { DetectionReviewDrawer } from './components/DetectionReviewDrawer';
import { applyWebTheme, loadSavedWebTheme, SENTINEL_THEMES, SentinelWebTheme } from './themes';

const ALL_LAYERS = [
  'electrical',
  'plumbing',
  'hvac',
  'networking',
  'security',
  'environmental',
  'site',
  'appliance',
];

export const App: React.FC = () => {
  const [scene, setScene] = useState<TwinSceneResponse | null>(null);
  const [detections, setDetections] = useState<EquipmentDetection[]>([]);
  const [selectedAssetId, setSelectedAssetId] = useState<string | null>(null);
  const [servicePage, setServicePage] = useState<AssetServicePageResponse | null>(null);
  const [showReviewQueue, setShowReviewQueue] = useState(false);
  const [highlightedDetId, setHighlightedDetId] = useState<string | null>(null);

  const [activeLayers, setActiveLayers] = useState<Set<string>>(new Set(ALL_LAYERS));
  const [activeFloorId, setActiveFloorId] = useState<string | null>(null);
  const [xrayWalls, setXrayWalls] = useState(false);
  const [showConnections, setShowConnections] = useState(true);
  const [showPendingGhosts, setShowPendingGhosts] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [theme, setTheme] = useState<SentinelWebTheme>(() => loadSavedWebTheme());

  useEffect(() => {
    applyWebTheme(theme);
  }, [theme]);

  const fetchScene = useCallback(async () => {
    try {
      setErrorMsg(null);
      const [sceneRes, detRes] = await Promise.all([
        fetch('/api/v1/twin/scene'),
        fetch('/api/v1/twin/detections'),
      ]);
      if (!sceneRes.ok) throw new Error(`API ${sceneRes.status}`);
      const sData: TwinSceneResponse = await sceneRes.json();
      const dData: { detections: EquipmentDetection[] } = await detRes.json();
      setScene(sData);
      setDetections(dData.detections || []);
    } catch (err) {
      setErrorMsg(`Cannot reach sentinel-twin Rust API (port 8765): ${(err as Error).message}`);
    }
  }, []);

  const fetchServicePage = useCallback(async (assetId: string) => {
    const resp = await fetch(`/api/v1/twin/assets/${assetId}`);
    if (resp.ok) {
      const data: AssetServicePageResponse = await resp.json();
      setServicePage(data);
    }
  }, []);

  useEffect(() => {
    fetchScene();
  }, [fetchScene]);

  useEffect(() => {
    if (selectedAssetId) {
      setShowReviewQueue(false);
      fetchServicePage(selectedAssetId);
    } else {
      setServicePage(null);
    }
  }, [selectedAssetId, fetchServicePage]);

  const toggleLayer = (layer: string) => {
    setActiveLayers((prev) => {
      const next = new Set(prev);
      if (next.has(layer)) next.delete(layer);
      else next.add(layer);
      return next;
    });
  };

  const pendingCount = detections.filter((d) => d.review_status === 'pending_review').length;

  return (
    <div style={{ display: 'flex', flexDirection: 'column', width: '100%', height: '100%' }}>
      {/* Top Gruvbox Workbench Header */}
      <header
        style={{
          height: 52,
          padding: '0 16px',
          background: 'var(--bg0)',
          borderBottom: '1px solid var(--bg1)',
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 12,
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
          <div
            style={{
              width: 30,
              height: 30,
              borderRadius: 8,
              background: '#1d2021',
              border: '1px solid #fe8019',
              display: 'grid',
              placeItems: 'center',
            }}
          >
            <Box size={16} color="#fe8019" />
          </div>
          <div>
            <div style={{ fontSize: 14, fontWeight: 800, color: '#fbf1c7', letterSpacing: '0.02em' }}>
              SENTINEL DIGITAL TWIN
            </div>
            <div className="mono" style={{ fontSize: 10, color: '#a89984' }}>
              Rust + Diesel + SQLite • Clickable 3D Equipment & Service Pages
            </div>
          </div>
        </div>

        {/* Viewport Controls */}
        <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
          {scene && scene.floors && scene.floors.length > 0 && (
            <div style={{ display: 'flex', alignItems: 'center', gap: 3, background: '#1d2021', padding: 3, borderRadius: 8, border: '1px solid #3c3836' }}>
              <button
                className={`btn ${activeFloorId === null ? 'btn-primary' : ''}`}
                style={{ padding: '4px 8px', fontSize: 11 }}
                onClick={() => setActiveFloorId(null)}
              >
                All
              </button>
              {scene.floors.map((fl) => (
                <button
                  key={fl.id}
                  className={`btn ${activeFloorId === fl.id ? 'btn-primary' : ''}`}
                  style={{ padding: '4px 8px', fontSize: 11 }}
                  onClick={() => setActiveFloorId(fl.id)}
                >
                  {fl.name}
                </button>
              ))}
            </div>
          )}
          <select
            className="btn"
            aria-label="Theme Selector"
            value={theme.id}
            onChange={(e) => {
              const found = SENTINEL_THEMES.find((t) => t.id === e.target.value);
              if (found) setTheme(found);
            }}
          >
            {SENTINEL_THEMES.map((t) => (
              <option key={t.id} value={t.id}>
                Theme: {t.name}
              </option>
            ))}
          </select>
          <button
            className={`btn ${xrayWalls ? 'btn-primary' : ''}`}
            onClick={() => setXrayWalls(!xrayWalls)}
          >
            <Eye size={13} /> X-Ray Walls
          </button>
          <button
            className={`btn ${showConnections ? 'btn-primary' : ''}`}
            onClick={() => setShowConnections(!showConnections)}
          >
            <Network size={13} /> System Runs
          </button>
          <button
            className={`btn ${showReviewQueue ? 'btn-primary' : ''}`}
            onClick={() => {
              setSelectedAssetId(null);
              setShowReviewQueue(!showReviewQueue);
            }}
          >
            <Sparkles size={13} /> AI Queue
            {pendingCount > 0 && (
              <span
                className="mono"
                style={{
                  background: '#fabd2f',
                  color: '#1d2021',
                  padding: '1px 6px',
                  borderRadius: 99,
                  fontSize: 10,
                  fontWeight: 800,
                }}
              >
                {pendingCount}
              </span>
            )}
          </button>
          <button className="btn" onClick={fetchScene} title="Reload Scene">
            <RefreshCw size={13} />
          </button>
        </div>
      </header>

      {/* Main Split Workspace */}
      <div style={{ flex: 1, display: 'flex', minHeight: 0 }}>
        {/* Left Sidebar: Layers & Pertinent Equipment Roster */}
        <aside
          style={{
            width: 270,
            borderRight: '1px solid #3c3836',
            background: '#222425',
            display: 'flex',
            flexDirection: 'column',
            overflow: 'hidden',
          }}
        >
          <div style={{ padding: 12, borderBottom: '1px solid #3c3836' }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 11, fontWeight: 700, color: '#a89984', marginBottom: 8 }}>
              <Layers size={12} /> INFRASTRUCTURE LAYERS
            </div>
            <div style={{ display: 'flex', flexWrap: 'wrap', gap: 5 }}>
              {ALL_LAYERS.map((layer) => {
                const on = activeLayers.has(layer);
                const col = DOMAIN_COLORS[layer];
                return (
                  <button
                    key={layer}
                    onClick={() => toggleLayer(layer)}
                    className="mono"
                    style={{
                      padding: '4px 8px',
                      borderRadius: 99,
                      fontSize: 10,
                      fontWeight: 700,
                      cursor: 'pointer',
                      border: `1px solid ${on ? col : '#3c3836'}`,
                      background: on ? `${col}22` : '#1d2021',
                      color: on ? col : '#7c6f64',
                    }}
                  >
                    {layer}
                  </button>
                );
              })}
            </div>
            <label style={{ display: 'flex', alignItems: 'center', gap: 6, marginTop: 10, fontSize: 11, color: '#a89984', cursor: 'pointer' }}>
              <input
                type="checkbox"
                checked={showPendingGhosts}
                onChange={(e) => setShowPendingGhosts(e.target.checked)}
              />
              Show pending AI wireframe boxes
            </label>
          </div>

          <div style={{ flex: 1, overflowY: 'auto', padding: 10 }}>
            <div className="mono" style={{ fontSize: 10, color: '#a89984', marginBottom: 8, paddingLeft: 4 }}>
              PHYSICAL EQUIPMENT IN SPACE ({scene?.equipment.length || 0})
            </div>
            {errorMsg && (
              <div style={{ fontSize: 11, color: '#fb4934', padding: 10, background: '#282828', borderRadius: 10, marginBottom: 8 }}>
                {errorMsg}
              </div>
            )}
            <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
              {(scene?.equipment || []).map((it) => {
                const isSel = selectedAssetId === it.asset.id;
                const col = DOMAIN_COLORS[it.asset.asset_category] || '#fe8019';
                return (
                  <button
                    key={it.asset.id}
                    onClick={() => setSelectedAssetId(it.asset.id)}
                    style={{
                      textAlign: 'left',
                      padding: '9px 10px',
                      borderRadius: 10,
                      border: `1px solid ${isSel ? '#fe8019' : '#3c3836'}`,
                      background: isSel ? '#3c3836' : '#282828',
                      color: '#ebdbb2',
                      cursor: 'pointer',
                    }}
                  >
                    <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 6 }}>
                      <span style={{ fontSize: 12, fontWeight: 700, color: '#fbf1c7' }}>{it.asset.name}</span>
                      <span style={{ width: 8, height: 8, borderRadius: 99, background: col, flexShrink: 0 }} />
                    </div>
                    <div className="mono" style={{ fontSize: 10, color: '#a89984', marginTop: 2 }}>
                      {it.asset.manufacturer || it.model.equipment_class}
                      {it.asset.model_number ? ` • ${it.asset.model_number}` : ''}
                    </div>
                  </button>
                );
              })}
            </div>
          </div>
        </aside>

        {/* Center 3D Interactive Viewport */}
        <main style={{ flex: 1, position: 'relative', minWidth: 0 }}>
          <TwinViewport3D
            sceneData={scene}
            pendingDetections={detections}
            selectedAssetId={selectedAssetId}
            activeLayers={activeLayers}
            activeFloorId={activeFloorId}
            xrayWalls={xrayWalls}
            showConnections={showConnections}
            showPendingGhosts={showPendingGhosts}
            themeBgHex={theme.bg0_h}
            onSelectAsset={(id) => setSelectedAssetId(id)}
            onSelectDetection={(detId) => {
              setSelectedAssetId(null);
              setHighlightedDetId(detId);
              setShowReviewQueue(true);
            }}
          />
        </main>

        {/* Right Drawer: Equipment Service Page OR AI Detection Review Queue */}
        {(servicePage || showReviewQueue) && (
          <aside
            style={{
              width: 430,
              borderLeft: '1px solid #3c3836',
              background: '#1d2021',
              overflow: 'hidden',
            }}
          >
            {servicePage ? (
              <AssetServicePage
                data={servicePage}
                onClose={() => setSelectedAssetId(null)}
                onJumpToAsset={(id) => setSelectedAssetId(id)}
                onRefresh={() => {
                  if (selectedAssetId) fetchServicePage(selectedAssetId);
                  fetchScene();
                }}
              />
            ) : (
              <DetectionReviewDrawer
                detections={detections}
                highlightedId={highlightedDetId}
                onClose={() => setShowReviewQueue(false)}
                onApproved={(newAssetId) => {
                  fetchScene();
                  setSelectedAssetId(newAssetId);
                }}
                onChanged={fetchScene}
              />
            )}
          </aside>
        )}
      </div>
    </div>
  );
};
