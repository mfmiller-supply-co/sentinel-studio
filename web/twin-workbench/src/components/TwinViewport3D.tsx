import React, { useEffect, useRef, useState } from 'react';
import * as THREE from 'three';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';
import { RoomEnvironment } from 'three/examples/jsm/environments/RoomEnvironment.js';
import {
  DOMAIN_COLORS,
  EquipmentDetection,
  SceneEquipmentItem,
  TwinSceneResponse,
} from '../types';

interface Props {
  sceneData: TwinSceneResponse | null;
  pendingDetections: EquipmentDetection[];
  selectedAssetId: string | null;
  activeLayers: Set<string>;
  activeFloorId: string | null;
  xrayWalls: boolean;
  showConnections: boolean;
  showPendingGhosts: boolean;
  themeBgHex?: string;
  onSelectAsset: (assetId: string) => void;
  onSelectDetection: (detId: string) => void;
}

interface HoverTip {
  x: number;
  y: number;
  title: string;
  subtitle: string;
  domain: string;
  isPending?: boolean;
}

/// Canonical Building Z-up -> glTF / Three.js Y-up
function bldgToGltf(p: [number, number, number]): THREE.Vector3 {
  return new THREE.Vector3(p[0], p[2], -p[1]);
}

export const TwinViewport3D: React.FC<Props> = ({
  sceneData,
  pendingDetections,
  selectedAssetId,
  activeLayers,
  activeFloorId,
  xrayWalls,
  showConnections,
  showPendingGhosts,
  themeBgHex = '#1d2021',
  onSelectAsset,
  onSelectDetection,
}) => {
  const mountRef = useRef<HTMLDivElement | null>(null);
  const [hoverTip, setHoverTip] = useState<HoverTip | null>(null);

  const stateRefs = useRef({
    onSelectAsset,
    onSelectDetection,
    selectedAssetId,
  });
  stateRefs.current = { onSelectAsset, onSelectDetection, selectedAssetId };

  const threeRef = useRef<{
    scene: THREE.Scene;
    camera: THREE.PerspectiveCamera;
    renderer: THREE.WebGLRenderer;
    controls: OrbitControls;
    roomGroup: THREE.Group;
    equipmentGroup: THREE.Group;
    connectionsGroup: THREE.Group;
    ghostsGroup: THREE.Group;
    selectionBox: THREE.BoxHelper | null;
    clickableMeshes: THREE.Object3D[];
    assetRootMap: Map<string, THREE.Object3D>;
  } | null>(null);

  // 1. Initialize Three.js WebGL scene once
  useEffect(() => {
    const container = mountRef.current;
    if (!container) return;

    const scene = new THREE.Scene();
    scene.background = new THREE.Color('#1d2021');
    scene.fog = new THREE.Fog('#1d2021', 80, 260);

    const camera = new THREE.PerspectiveCamera(
      46,
      container.clientWidth / Math.max(container.clientHeight, 1),
      0.1,
      500
    );
    camera.position.set(16, 18, 22);

    const renderer = new THREE.WebGLRenderer({ antialias: true, powerPreference: 'high-performance' });
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    renderer.setSize(container.clientWidth, container.clientHeight);
    renderer.toneMapping = THREE.ACESFilmicToneMapping;
    renderer.toneMappingExposure = 1.15;
    renderer.shadowMap.enabled = true;
    renderer.shadowMap.type = THREE.PCFSoftShadowMap;
    container.appendChild(renderer.domElement);

    // Photorealistic Studio IBL Environment for Blender PBR metallic/roughness reflections
    const pmrem = new THREE.PMREMGenerator(renderer);
    scene.environment = pmrem.fromScene(new RoomEnvironment(), 0.04).texture;
    scene.environmentIntensity = 0.72;
    pmrem.dispose();

    const controls = new OrbitControls(camera, renderer.domElement);
    controls.enableDamping = true;
    controls.dampingFactor = 0.08;
    controls.target.set(2.1, 1.0, -1.8);
    controls.maxPolarAngle = Math.PI * 0.49;

    // Warm studio lighting with soft 2048px shadows
    const hemi = new THREE.HemisphereLight('#fbf1c7', '#282828', 0.65);
    scene.add(hemi);

    const key = new THREE.DirectionalLight('#fff4d6', 1.65);
    key.position.set(24, 38, 28);
    key.castShadow = true;
    key.shadow.mapSize.set(2048, 2048);
    key.shadow.camera.near = 1.0;
    key.shadow.camera.far = 140;
    key.shadow.camera.left = -45;
    key.shadow.camera.right = 45;
    key.shadow.camera.top = 45;
    key.shadow.camera.bottom = -45;
    key.shadow.bias = -0.0005;
    scene.add(key);

    const rim = new THREE.DirectionalLight('#83a598', 0.55);
    rim.position.set(-22, 18, -26);
    scene.add(rim);

    // Subtle full-site metric reference grid
    const grid = new THREE.GridHelper(80, 40, '#3c3836', '#262423');
    grid.position.set(0, -2.2, 0);
    scene.add(grid);

    const roomGroup = new THREE.Group();
    const equipmentGroup = new THREE.Group();
    const connectionsGroup = new THREE.Group();
    const ghostsGroup = new THREE.Group();
    scene.add(roomGroup, equipmentGroup, connectionsGroup, ghostsGroup);

    threeRef.current = {
      scene,
      camera,
      renderer,
      controls,
      roomGroup,
      equipmentGroup,
      connectionsGroup,
      ghostsGroup,
      selectionBox: null,
      clickableMeshes: [],
      assetRootMap: new Map(),
    };

    const raycaster = new THREE.Raycaster();
    const pointer = new THREE.Vector2();
    let pointerDownPos = { x: 0, y: 0 };

    const findClickableHit = (clientX: number, clientY: number) => {
      const ctx = threeRef.current;
      if (!ctx) return null;
      const rect = renderer.domElement.getBoundingClientRect();
      pointer.x = ((clientX - rect.left) / rect.width) * 2 - 1;
      pointer.y = -((clientY - rect.top) / rect.height) * 2 + 1;
      raycaster.setFromCamera(pointer, camera);
      const hits = raycaster.intersectObjects(ctx.clickableMeshes, true);
      for (const h of hits) {
        let cur: THREE.Object3D | null = h.object;
        while (cur) {
          if (cur.userData?.physical_asset_id || cur.userData?.pending_detection_id) {
            return cur;
          }
          cur = cur.parent;
        }
      }
      return null;
    };

    const onPointerMove = (ev: PointerEvent) => {
      const hit = findClickableHit(ev.clientX, ev.clientY);
      if (hit) {
        renderer.domElement.style.cursor = 'pointer';
        const rect = container.getBoundingClientRect();
        setHoverTip({
          x: ev.clientX - rect.left + 14,
          y: ev.clientY - rect.top + 14,
          title: hit.userData.label || 'Equipment',
          subtitle: hit.userData.subtitle || 'Click to open Service Page',
          domain: hit.userData.domain || 'electrical',
          isPending: Boolean(hit.userData.pending_detection_id),
        });
      } else {
        renderer.domElement.style.cursor = 'grab';
        setHoverTip(null);
      }
    };

    const onPointerDown = (ev: PointerEvent) => {
      pointerDownPos = { x: ev.clientX, y: ev.clientY };
    };

    const onPointerUp = (ev: PointerEvent) => {
      const dx = ev.clientX - pointerDownPos.x;
      const dy = ev.clientY - pointerDownPos.y;
      if (Math.hypot(dx, dy) > 5) return; // Ignore orbit drags
      const hit = findClickableHit(ev.clientX, ev.clientY);
      if (!hit) return;
      if (hit.userData.physical_asset_id) {
        stateRefs.current.onSelectAsset(hit.userData.physical_asset_id);
      } else if (hit.userData.pending_detection_id) {
        stateRefs.current.onSelectDetection(hit.userData.pending_detection_id);
      }
    };

    renderer.domElement.addEventListener('pointermove', onPointerMove);
    renderer.domElement.addEventListener('pointerdown', onPointerDown);
    renderer.domElement.addEventListener('pointerup', onPointerUp);

    const onResize = () => {
      if (!container) return;
      camera.aspect = container.clientWidth / Math.max(container.clientHeight, 1);
      camera.updateProjectionMatrix();
      renderer.setSize(container.clientWidth, container.clientHeight);
    };
    window.addEventListener('resize', onResize);

    let rafId = 0;
    const animate = () => {
      rafId = requestAnimationFrame(animate);
      controls.update();
      renderer.render(scene, camera);
    };
    animate();

    return () => {
      cancelAnimationFrame(rafId);
      window.removeEventListener('resize', onResize);
      renderer.domElement.removeEventListener('pointermove', onPointerMove);
      renderer.domElement.removeEventListener('pointerdown', onPointerDown);
      renderer.domElement.removeEventListener('pointerup', onPointerUp);
      controls.dispose();
      renderer.dispose();
      if (renderer.domElement.parentNode === container) {
        container.removeChild(renderer.domElement);
      }
    };
  }, []);

  // 2. Load room shell GLBs + clickable equipment GLBs + system polylines whenever scene changes
  useEffect(() => {
    const ctx = threeRef.current;
    if (!ctx || !sceneData) return;

    const loader = new GLTFLoader();
    ctx.roomGroup.clear();
    ctx.equipmentGroup.clear();
    ctx.connectionsGroup.clear();
    ctx.ghostsGroup.clear();
    ctx.clickableMeshes = [];
    ctx.assetRootMap.clear();
    if (ctx.selectionBox) {
      ctx.scene.remove(ctx.selectionBox);
      ctx.selectionBox = null;
    }

    const visibleRoomIds = new Set<string>(
      sceneData.rooms
        .filter((r) => !activeFloorId || r.parent_id === activeFloorId)
        .map((r) => r.id)
    );
    const roomLayerById = new Map<string, string>(
      sceneData.rooms.map((r) => [r.id, r.layer || 'architectural'])
    );

    const visibleShells = sceneData.room_shells.filter((s) => visibleRoomIds.has(s.room_id));
    let shellsLoaded = 0;
    const autoFrame = () => {
      const box = new THREE.Box3();
      box.expandByObject(ctx.roomGroup);
      box.expandByObject(ctx.equipmentGroup);
      if (box.isEmpty()) return;
      const center = new THREE.Vector3();
      const sphere = new THREE.Sphere();
      box.getCenter(center);
      box.getBoundingSphere(sphere);
      const r = Math.max(sphere.radius, 2.5);
      ctx.controls.target.copy(center);
      ctx.camera.position.set(center.x - r * 1.15, center.y + r * 0.95, center.z + r * 1.35);
      ctx.controls.update();
    };

    // Load visible room architectural shells
    for (const shell of visibleShells) {
      const layer = roomLayerById.get(shell.room_id) || 'architectural';
      loader.load(shell.glb_url, (gltf) => {
        gltf.scene.traverse((child) => {
          if ((child as THREE.Mesh).isMesh) {
            const mesh = child as THREE.Mesh;
            mesh.receiveShadow = true;
            mesh.castShadow = !xrayWalls && layer !== 'site';
            const mat = mesh.material as THREE.MeshStandardMaterial;
            if (mat) {
              if (xrayWalls) {
                mat.transparent = true;
                mat.opacity = layer === 'site' ? 0.26 : layer === 'exterior' ? 0.12 : 0.22;
                mat.depthWrite = false;
              }
              mat.wireframe = false;
            }
          }
        });
        ctx.roomGroup.add(gltf.scene);
        shellsLoaded += 1;
        if (shellsLoaded === visibleShells.length) {
          autoFrame();
        }
      });
    }

    // Load clickable physical equipment GLB models
    const visibleEquipment: SceneEquipmentItem[] = sceneData.equipment.filter(
      (it) =>
        activeLayers.has(it.asset.asset_category) &&
        (!activeFloorId || !it.asset.room_id || visibleRoomIds.has(it.asset.room_id))
    );

    for (const item of visibleEquipment) {
      const m = item.model;
      const glbUrl = `/assets/${m.glb_relative_path}?v=${m.glb_sha256.slice(0, 8)}`;
      loader.load(glbUrl, (gltf) => {
        const root = gltf.scene;
        root.traverse((child) => {
          if ((child as THREE.Mesh).isMesh) {
            child.castShadow = true;
            child.receiveShadow = true;
          }
        });
        const pos = bldgToGltf([m.center_x, m.center_y, m.center_z]);
        root.position.copy(pos);
        root.rotation.y = (m.yaw_deg * Math.PI) / 180;
        root.userData = {
          physical_asset_id: item.asset.id,
          label: item.asset.name,
          subtitle: [item.asset.manufacturer, item.asset.model_number].filter(Boolean).join(' • ') || m.equipment_class,
          domain: item.asset.asset_category,
        };
        ctx.equipmentGroup.add(root);
        ctx.clickableMeshes.push(root);
        ctx.assetRootMap.set(item.asset.id, root);

        if (stateRefs.current.selectedAssetId === item.asset.id) {
          const box = new THREE.BoxHelper(root, '#fe8019');
          ctx.selectionBox = box;
          ctx.scene.add(box);
        }
      });
    }

    // Draw 3D infrastructure connection polylines (Electrical / Plumbing / Networking)
    if (showConnections) {
      for (const conn of sceneData.connections) {
        if (!activeLayers.has(conn.domain)) continue;
        const pts = conn.points_bldg_z_up.map(bldgToGltf);
        if (pts.length < 2) continue;

        const isHighlighted =
          selectedAssetId !== null &&
          (conn.source_asset_id === selectedAssetId || conn.target_asset_id === selectedAssetId);

        const color = isHighlighted ? '#fe8019' : DOMAIN_COLORS[conn.domain] || '#ebdbb2';
        const geo = new THREE.BufferGeometry().setFromPoints(pts);

        if (conn.verification_tier === 'inferred') {
          const mat = new THREE.LineDashedMaterial({
            color,
            dashSize: 0.12,
            gapSize: 0.08,
            transparent: true,
            opacity: isHighlighted ? 1.0 : 0.72,
          });
          const line = new THREE.Line(geo, mat);
          line.computeLineDistances();
          ctx.connectionsGroup.add(line);
        } else {
          // Render crisp slender 3D tube for measured runs (thicker for underground site lines)
          const curve = new THREE.CatmullRomCurve3(pts, false, 'catmullrom', 0.05);
          const baseRadius = conn.domain === 'site' ? 0.065 : 0.018;
          const tube = new THREE.TubeGeometry(curve, Math.max(pts.length * 8, 16), isHighlighted ? baseRadius * 1.4 : baseRadius, 8, false);
          const mat = new THREE.MeshStandardMaterial({
            color,
            emissive: color,
            emissiveIntensity: isHighlighted ? 0.55 : 0.22,
            roughness: 0.4,
          });
          ctx.connectionsGroup.add(new THREE.Mesh(tube, mat));
        }
      }
    }

    // Draw wireframe ghost previews for pending AI detections (click to open Review Queue!)
    if (showPendingGhosts) {
      for (const det of pendingDetections.filter((d) => d.review_status === 'pending_review')) {
        if (!det.obb_3d_json) continue;
        try {
          const obb = JSON.parse(det.obb_3d_json) as {
            center: [number, number, number];
            size: [number, number, number];
            yaw_deg: number;
          };
          const geo = new THREE.BoxGeometry(obb.size[0], obb.size[2], obb.size[1]);
          const mat = new THREE.MeshBasicMaterial({
            color: '#fabd2f',
            wireframe: true,
            transparent: true,
            opacity: 0.85,
          });
          const ghost = new THREE.Mesh(geo, mat);
          ghost.position.copy(bldgToGltf(obb.center));
          ghost.rotation.y = ((obb.yaw_deg || 0) * Math.PI) / 180;
          ghost.userData = {
            pending_detection_id: det.id,
            label: `[AI PENDING] ${det.suggested_name}`,
            subtitle: `${det.vision_backend} (${Math.round(det.confidence * 100)}%) — Click to approve & mint 3D model`,
            domain: det.domain,
          };
          ctx.ghostsGroup.add(ghost);
          ctx.clickableMeshes.push(ghost);
        } catch {
          // ignore malformed obb
        }
      }
    }
  }, [sceneData, pendingDetections, activeLayers, activeFloorId, xrayWalls, showConnections, showPendingGhosts, selectedAssetId]);

  // 3. Update 3D background/fog live when Theme Engine switches
  useEffect(() => {
    const ctx = threeRef.current;
    if (!ctx) return;
    ctx.scene.background = new THREE.Color(themeBgHex);
    ctx.scene.fog = new THREE.Fog(themeBgHex, 80, 260);
  }, [themeBgHex]);

  // 4. Update selection highlight box immediately when selectedAssetId changes
  useEffect(() => {
    const ctx = threeRef.current;
    if (!ctx) return;
    if (ctx.selectionBox) {
      ctx.scene.remove(ctx.selectionBox);
      ctx.selectionBox = null;
    }
    if (selectedAssetId) {
      const root = ctx.assetRootMap.get(selectedAssetId);
      if (root) {
        const box = new THREE.BoxHelper(root, '#fe8019');
        ctx.selectionBox = box;
        ctx.scene.add(box);
      }
    }
  }, [selectedAssetId]);

  return (
    <div style={{ position: 'relative', width: '100%', height: '100%' }}>
      <div ref={mountRef} style={{ width: '100%', height: '100%' }} />

      {hoverTip && (
        <div
          style={{
            position: 'absolute',
            left: hoverTip.x,
            top: hoverTip.y,
            pointerEvents: 'none',
            background: 'rgba(29, 32, 33, 0.94)',
            border: `1px solid ${hoverTip.isPending ? '#fabd2f' : DOMAIN_COLORS[hoverTip.domain] || '#fe8019'}`,
            borderRadius: 10,
            padding: '8px 11px',
            maxWidth: 280,
            boxShadow: '0 10px 24px rgba(0,0,0,0.45)',
            zIndex: 20,
          }}
        >
          <div style={{ fontSize: 12, fontWeight: 700, color: '#fbf1c7' }}>{hoverTip.title}</div>
          <div style={{ fontSize: 11, color: '#a89984', marginTop: 2 }}>{hoverTip.subtitle}</div>
        </div>
      )}

      <div
        className="mono"
        style={{
          position: 'absolute',
          left: 14,
          bottom: 14,
          fontSize: 11,
          color: '#a89984',
          background: 'rgba(29,32,33,0.82)',
          border: '1px solid #3c3836',
          padding: '6px 10px',
          borderRadius: 9,
          pointerEvents: 'none',
        }}
      >
        Drag: Orbit • Right-Drag: Pan • Scroll: Zoom • Click any 3D equipment model → Service Page
      </div>
    </div>
  );
};
