<script lang="ts">
  import { onMount } from 'svelte';
  import L from 'leaflet';
  import 'leaflet/dist/leaflet.css';
  import { getAppState } from '../../lib/state/app.svelte';
  import { getActivityState, isTuned } from '../../lib/state/activity.svelte';
  import { getIncidentsState } from '../../lib/state/incidents.svelte';
  import { getPlaybackState } from '../../lib/state/playback.svelte';
  import { getAircraftState, type Aircraft } from '../../lib/state/aircraft.svelte';
  import { aircraftSvg } from '../../lib/utils/aircraft-icons';
  import { region } from '../../lib/api/systems';
  import { fetchLayer } from '../../lib/api/layers';
  import { formatRelativeTime, formatTime } from '../../lib/utils/format';
  import { isIncidentSerious } from '../../lib/utils/channels.svelte';
  import type { Incident, ChannelInfo, TuneChannelHandler } from '../../lib/api/types';

  interface Props {
    ontunechannel?: TuneChannelHandler;
    onplayrecordings?: (detail: { channel: { system_id: number; tgid: number }; incident: Incident }) => void;
  }

  let { ontunechannel, onplayrecordings }: Props = $props();

  const appState = getAppState();
  const activityState = getActivityState();
  const incidentsState = getIncidentsState();
  const pb = getPlaybackState();
  const aircraftState = getAircraftState();

  let mapEl: HTMLDivElement;
  let map: L.Map;
  let geoJsonLayer: L.LayerGroup;
  let incidentLayer: L.LayerGroup;
  let aircraftLayer: L.LayerGroup;
  let trailLayer: L.LayerGroup;

  // Aircraft trail polylines
  const trailLines = new Map<string, L.Polyline>();

  // Aircraft animation state
  const aircraftMarkers = new Map<string, {
    marker: L.Marker;
    prevLat: number;
    prevLon: number;
    prevTrack: number;
    targetLat: number;
    targetLon: number;
    targetTrack: number;
    startTime: number;
  }>();
  let animFrameId: number;

  function getAircraftIcon(ac: Aircraft): L.DivIcon {
    const svg = aircraftSvg(ac.type);
    return L.divIcon({
      html: `<div class="aircraft-marker" style="transform: rotate(${ac.track}deg); transform-origin: center center;">${svg}</div>`,
      className: '',
      iconSize: [48, 48],
      iconAnchor: [24, 24],
    });
  }

  function lerp(a: number, b: number, t: number): number {
    return a + (b - a) * t;
  }

  function lerpAngle(a: number, b: number, t: number): number {
    let diff = b - a;
    if (diff > 180) diff -= 360;
    if (diff < -180) diff += 360;
    return a + diff * t;
  }

  let lastStaleCheck = 0;

  function animateAircraft() {
    const now = performance.now();
    const duration = 3000; // match poll interval

    for (const [, state] of aircraftMarkers) {
      const elapsed = now - state.startTime;
      const t = Math.min(elapsed / duration, 1);

      const lat = lerp(state.prevLat, state.targetLat, t);
      const lon = lerp(state.prevLon, state.targetLon, t);
      const track = lerpAngle(state.prevTrack, state.targetTrack, t);

      state.marker.setLatLng([lat, lon]);
      const el = state.marker.getElement();
      if (el) {
        const inner = el.querySelector('.aircraft-marker') as HTMLElement;
        if (inner) inner.style.transform = `rotate(${track}deg)`;
      }
    }

    // Periodic stale sweep every 5s in case no new updates arrive
    if (now - lastStaleCheck > 5000) {
      lastStaleCheck = now;
      const wallNow = Date.now();
      for (const [hex, state] of aircraftMarkers) {
        // Check if the aircraft state hasn't been updated in 30s
        // We approximate by checking if startTime is old and animation is done
        if (now - state.startTime > 30_000) {
          aircraftLayer?.removeLayer(state.marker);
          aircraftMarkers.delete(hex);
        }
      }
    }

    animFrameId = requestAnimationFrame(animateAircraft);
  }

  interface MapShape {
    key: number;
    name: string;
    department_name: string;
    system_id: number;
    geometry: any;
    channels: ChannelInfo[];
    tgids?: number[];
    precinct?: string;
    sector?: string;
    active: boolean;
    tuned: boolean;
    playback: boolean;
    layer?: L.GeoJSON;
  }

  let shapes: MapShape[] = [];
  let shapesByKey = new Map<number, MapShape>();

  const defaultColor = '#4a9eff';
  const defaultWeight = 1;

  function getShapeStyle(shape: MapShape): L.PathOptions {
    if (shape.playback) {
      return { weight: 2.5, color: '#ec4899', fillOpacity: 0.35 };
    } else if (shape.active && shape.tuned) {
      return { weight: 2, color: '#f97316', fillOpacity: 0.3 };
    } else if (shape.active) {
      return { weight: 1.5, color: '#60a5fa', fillOpacity: 0.2 };
    } else if (shape.tuned) {
      return { weight: 1, color: '#22c55e', fillOpacity: 0.15 };
    }
    return { weight: defaultWeight, color: defaultColor, fillOpacity: 0.08 };
  }

  // Inline SVG icon paths for incident markers (rendered inside Leaflet divIcon)
  // Each is designed for a 20x20 viewBox, stroke-based, white fill on dark bg
  const incidentIcons = {
    // Siren — dome/cup shape with light rays
    serious: `<path d="M4 15h12v-2H4z" fill="white" opacity="0.9"/><path d="M5 13V9a5 5 0 0110 0v4z" fill="white" opacity="0.9"/><path d="M10 3v2M3 7l1.5 1M17 7l-1.5 1" stroke="white" stroke-width="1.5" stroke-linecap="round"/>`,
    // Cross — medical
    aid: `<path d="M7.5 4h5v4.5H17v5h-4.5V18h-5v-4.5H3v-5h4.5V4z" fill="white" opacity="0.9"/>`,
    // Pill capsule
    lowAcuity: `<rect x="2" y="6" width="16" height="8" rx="4" fill="none" stroke="white" stroke-width="1.8"/><path d="M10 6v8" stroke="white" stroke-width="1.5"/><rect x="10" y="6" width="8" height="8" rx="4" fill="white" opacity="0.35"/>`,
    // Flame — jagged edges with inner flicker
    fire: `<path d="M10 1.5 L8 5 L5.5 4 L5 8 L3 7.5 C3 12 5.5 18 10 18 C14.5 18 17 12 17 7.5 L15 8 L14.5 4 L12 5 Z" fill="white" opacity="0.95"/><path d="M10 8 L9 10 L7.5 9.5 C7.5 12 8.5 15 10 15 C11.5 15 12.5 12 12.5 9.5 L11 10 Z" fill="currentColor" opacity="0.25"/>`,
  };

  function getIncidentIcon(incident: Incident & { serious?: boolean }): L.DivIcon {
    let iconSvg: string;
    let color: string;
    let stroke: string | undefined;
    if (incident.serious) {
      iconSvg = incidentIcons.serious;
      color = '#dc2626';
    } else if (/aid|medic/i.test(incident.type)) {
      iconSvg = incidentIcons.aid;
      color = '#2563eb';
    } else if (/low acuity|overdose/i.test(incident.type)) {
      iconSvg = incidentIcons.lowAcuity;
      color = '#7c3aed';
    } else {
      iconSvg = incidentIcons.fire;
      color = '#ea580c';
      stroke = '#facc15';
    }
    const strokeColor = stroke || 'rgba(255,255,255,0.9)';
    const strokeWidth = stroke ? '1.5' : '0.75';

    const activeClass = incident.active ? 'incident-marker-active' : 'incident-marker-inactive';
    const size = incident.active ? 44 : 36;
    const iconSize = incident.active ? 20 : 16;
    const iconOffset = 22 - iconSize / 2;
    // Marker: pin shape with embedded SVG icon
    // viewBox is 44x56: 44 wide circle area + 12px triangular point
    const html = `<div class="incident-marker ${activeClass}">
      <svg width="${size}" height="${size * 56/44}" viewBox="0 0 44 56" fill="none" xmlns="http://www.w3.org/2000/svg">
        <path d="M22 56 L12 40 A21 21 0 1 1 32 40 Z" fill="${color}" stroke="${strokeColor}" stroke-width="${strokeWidth}"/>
        <circle cx="22" cy="22" r="16" fill="rgba(0,0,0,0.25)"/>
        <svg x="${iconOffset}" y="${iconOffset}" width="${iconSize}" height="${iconSize}" viewBox="0 0 20 20">${iconSvg}</svg>
      </svg>
    </div>`;

    const anchor: [number, number] = [size / 2, size * 56 / 44];
    return L.divIcon({
      html,
      className: '',
      iconSize: [size, size * 56 / 44],
      iconAnchor: anchor,
    });
  }

  function getRelevantChannels(incident: Incident & { serious?: boolean }): Array<{ name: string; system_id: number; tgid: number }> {
    const sysMap = appState.systemByTGID;
    const enrich = (ch: { system_id: number; tgid: number }) => {
      const info = sysMap[ch.system_id]?.[ch.tgid];
      return { ...ch, name: info?.name || 'Channel ' + ch.tgid };
    };

    const kind = /aid|medic|low acuity|overdose/i.test(incident.type) ? 'medical'
      : /fire|RED|alarm/i.test(incident.type) ? 'fire' : 'default';
    const groups = region.incident_channels;
    return Object.entries(groups?.[kind] ?? groups?.default ?? {}).flatMap(([system, tgids]) =>
      tgids.map(tgid => enrich({system_id: +system, tgid})),
    );
  }

  onMount(() => {
    const container = mapEl;
    map = L.map(container, {
      center: region.center,
      zoom: region.zoom,
      maxZoom: 19,
    });

    const carto = import.meta.env.VITE_CARTO_KEY;
    const url = carto
      ? 'https://{s}.basemaps.cartocdn.com/dark_all/{z}/{x}/{y}{r}.png?key=' + encodeURIComponent(carto)
      : 'https://tile.openstreetmap.org/{z}/{x}/{y}.png';
    L.tileLayer(url, {
      attribution: '&copy; <a href="https://www.openstreetmap.org/copyright">OpenStreetMap</a>' +
        (carto ? ' &copy; <a href="https://carto.com/">CARTO</a>' : ''),
      maxZoom: 19,
    }).addTo(map);

    geoJsonLayer = L.layerGroup().addTo(map);
    incidentLayer = L.layerGroup().addTo(map);
    aircraftLayer = L.layerGroup().addTo(map);
    trailLayer = L.layerGroup().addTo(map);
    animFrameId = requestAnimationFrame(animateAircraft);

    // Global event delegation for incident recording links
    function handleRecordingClick(ev: MouseEvent) {
      const link = (ev.target as HTMLElement).closest('.incident-recording-link') as HTMLAnchorElement | null;
      if (!link) return;
      ev.preventDefault();
      const sysId = Number(link.dataset.sysid);
      const tgid = Number(link.dataset.tgid);
      const incident = incidentsState.incidents.find(i => i.incident_id === link.dataset.incident);
      if (incident) onplayrecordings?.({ channel: { system_id: sysId, tgid }, incident });
    }

    // Global event delegation for zone tune links
    function handleTuneClick(ev: MouseEvent) {
      const link = (ev.target as HTMLElement).closest('.zone-tune-link') as HTMLAnchorElement | null;
      if (!link) return;
      ev.preventDefault();
      const sysId = Number(link.dataset.sysid);
      const tgid = Number(link.dataset.tgid);
      ontunechannel?.({ system_id: sysId, tgid, addOnly: true });
    }

    container.addEventListener('click', handleRecordingClick);
    container.addEventListener('click', handleTuneClick);

    // A sidebar resize doesn't fire window.resize.
    const ro = new ResizeObserver(() => map.invalidateSize());
    ro.observe(container);

    return () => {
      cancelAnimationFrame(animFrameId);
      ro.disconnect();
      container.removeEventListener('click', handleRecordingClick);
      container.removeEventListener('click', handleTuneClick);
      map.remove();
    };
  });

  // Load layers when systems change
  $effect(() => {
    if (appState.systems.length > 0 && map) {
      let current = true;
      loadLayers(() => current);
      return () => { current = false; };
    }
  });

  // Update shape styles reactively on activity and playback changes
  $effect(() => {
    const items = activityState.activityItems;
    const tunedTgids = activityState.tunedTgids;
    // Trigger reactivity on items, tunedTgids, and playback channel
    void items.length;
    void Object.keys(tunedTgids).length;
    void pb.activeSystemId;
    void pb.activeTgid;

    updateShapeStyles();
  });

  // Update incident markers
  $effect(() => {
    const incidents = incidentsState.incidents;
    if (!map || !incidentLayer) return;

    incidentLayer.clearLayers();

    for (const incident of incidents) {
      const enriched = {
        ...incident,
        serious: isIncidentSerious(incident),
      };

      const marker = L.marker([incident.latitude, incident.longitude], {
        icon: getIncidentIcon(enriched),
        zIndexOffset: incident.active ? (enriched.serious ? 2000 : 1000) : 0,
      });

      const relevantChannels = getRelevantChannels(enriched);

      const statusClass = incident.active ? 'incident-active' : 'incident-ended';
      const statusText = incident.active ? 'Active' : 'Ended';
      let popupHtml = `<div class="incident-popup">
        <div class="incident-popup-type">${escapeText(incident.type)}</div>
        <div class="incident-popup-meta">
          <span class="incident-popup-tag ${statusClass}">${statusText}</span>
          <span class="incident-popup-tag incident-time">${formatTime(incident.datetime)}, ${formatRelativeTime(incident.datetime)}</span>
        </div>
        <div class="incident-popup-tags">
          <span class="incident-popup-tag incident-location">\u{1F4CD} ${escapeText(incident.address)}</span>
          <span class="incident-popup-tag incident-id">${escapeText(incident.incident_id)}</span>
        </div>
        <div class="incident-popup-tags">
          ${incident.units.map((u: string) => `<span class="incident-popup-tag incident-unit">${escapeText(u)}</span>`).join('')}
        </div>`;

      if (relevantChannels.length > 0) {
        popupHtml += '<div class="incident-popup-recordings"><span class="incident-popup-label">Recordings</span>';
        for (const ch of relevantChannels) {
          popupHtml += `<a href="#" class="incident-recording-link" data-sysid="${ch.system_id}" data-tgid="${ch.tgid}" data-incident="${escapeText(incident.incident_id)}">${escapeText(ch.name || 'Channel ' + ch.tgid)}</a>`;
        }
        popupHtml += '</div>';
      }

      popupHtml += '</div>';

      marker.bindPopup(popupHtml, { maxWidth: 300, minWidth: 200 });
      marker.addTo(incidentLayer);
    }
  });

  // Update aircraft markers with smooth animation
  $effect(() => {
    const acList = aircraftState.aircraft;
    if (!map || !aircraftLayer) return;

    const now = performance.now();
    const staleThreshold = 30_000; // 30 seconds
    const wallNow = Date.now();
    const seen = new Set<string>();

    for (const ac of acList) {
      // Skip stale aircraft
      if (wallNow - ac.updated_at > staleThreshold) continue;
      seen.add(ac.hex);
      const existing = aircraftMarkers.get(ac.hex);

      if (existing) {
        // Update target for animation
        existing.prevLat = lerp(existing.prevLat, existing.targetLat,
          Math.min((now - existing.startTime) / 3000, 1));
        existing.prevLon = lerp(existing.prevLon, existing.targetLon,
          Math.min((now - existing.startTime) / 3000, 1));
        existing.prevTrack = lerpAngle(existing.prevTrack, existing.targetTrack,
          Math.min((now - existing.startTime) / 3000, 1));
        existing.targetLat = ac.lat;
        existing.targetLon = ac.lon;
        existing.targetTrack = ac.track;
        existing.startTime = now;

        // Update popup content
        existing.marker.setPopupContent(aircraftPopup(ac));
      } else {
        // New aircraft — create marker
        const marker = L.marker([ac.lat, ac.lon], {
          icon: getAircraftIcon(ac),
          zIndexOffset: 3000,
        });
        marker.bindPopup(aircraftPopup(ac), { maxWidth: 250, minWidth: 180 });
        marker.addTo(aircraftLayer);

        aircraftMarkers.set(ac.hex, {
          marker,
          prevLat: ac.lat,
          prevLon: ac.lon,
          prevTrack: ac.track,
          targetLat: ac.lat,
          targetLon: ac.lon,
          targetTrack: ac.track,
          startTime: now,
        });
      }
    }

    // Update trail polylines
    const trailColors: Record<string, string> = {
      helicopter: '#3b82f6',
      medevac: '#ef4444',
      fixed_wing: '#facc15',
    };
    for (const ac of acList) {
      if (!seen.has(ac.hex)) continue;
      const trail = aircraftState.getTrail(ac.hex);
      if (trail.length < 2) continue;
      const existing = trailLines.get(ac.hex);
      if (existing) {
        existing.setLatLngs(trail);
      } else {
        const color = trailColors[ac.type] || '#facc15';
        const line = L.polyline(trail, {
          color,
          weight: 2,
          opacity: 0.6,
          dashArray: '6 4',
        });
        line.addTo(trailLayer);
        trailLines.set(ac.hex, line);
      }
    }

    // Remove stale aircraft
    for (const [hex, state] of aircraftMarkers) {
      if (!seen.has(hex)) {
        aircraftLayer.removeLayer(state.marker);
        aircraftMarkers.delete(hex);
        const trail = trailLines.get(hex);
        if (trail) {
          trailLayer.removeLayer(trail);
          trailLines.delete(hex);
        }
      }
    }
  });

  function aircraftPopup(ac: Aircraft): string {
    const alt = ac.alt_baro > 0 ? `${ac.alt_baro.toLocaleString()} ft` : 'Ground';
    const speed = ac.gs > 0 ? `${Math.round(ac.gs)} kts` : '';
    const typeLabel = ac.type === 'medevac' ? 'Medevac' : ac.type === 'helicopter' ? 'Helicopter' : 'Fixed Wing';
    return `<div class="incident-popup">
      <div class="incident-popup-type">${escapeText(ac.label || ac.callsign || ac.hex)}</div>
      <div class="incident-popup-tags">
        <span class="incident-popup-tag" style="background:${ac.type === 'medevac' ? '#dc2626' : '#ca8a04'};color:white">${typeLabel}</span>
        ${ac.callsign ? `<span class="incident-popup-tag incident-id">${escapeText(ac.callsign)}</span>` : ''}
      </div>
      <div class="incident-popup-tags">
        <span class="incident-popup-tag incident-time">${alt}</span>
        ${speed ? `<span class="incident-popup-tag incident-time">${speed}</span>` : ''}
        <span class="incident-popup-tag incident-id">${escapeText(ac.hex)}</span>
      </div>
    </div>`;
  }

  function escapeText(text: string) {
    const span = document.createElement('span');
    span.textContent = text;
    return span.innerHTML.replaceAll('"', '&quot;');
  }

  async function loadLayers(isCurrent: () => boolean) {
    try {
      const layers = await Promise.all(Object.entries(region.layers).flatMap(([id, names]) =>
        names.map(async name => ({
          systemId: Number(id),
          layer: await fetchLayer(Number(id), name),
        })),
      ));
      if (!isCurrent()) return;
      const sysMap = appState.systemByTGID;

      geoJsonLayer.clearLayers();
      shapes = [];
      shapesByKey.clear();

      for (const { systemId, layer } of layers) {
        for (const dept of Object.values(layer.departments)) {
          for (const zone of dept.zones) {
            // Simple hash from stringified geometry
            const geoStr = JSON.stringify(zone.geometry);
            let hash = 0;
            for (let i = 0; i < geoStr.length; i++) {
              const chr = geoStr.charCodeAt(i);
              hash = ((hash << 5) - hash) + chr;
              hash |= 0;
            }

            const channels: ChannelInfo[] = [];
            if (zone.tgids) {
              for (const tgid of zone.tgids) {
                const ch = sysMap[systemId]?.[tgid];
                if (ch) channels.push(ch);
              }
            }

            const shape: MapShape = {
              key: hash,
              name: zone.name,
              department_name: dept.name,
              system_id: systemId,
              geometry: zone.geometry,
              channels,
              tgids: zone.tgids,
              precinct: zone.precinct,
              sector: zone.sector,
              active: false,
              tuned: false,
              playback: false,
            };

            const geoJson = L.geoJSON(zone.geometry as any, {
              style: () => getShapeStyle(shape),
            });

            // Popup with channel links
            let popupHtml = `<div class="incident-popup">
              <div class="incident-popup-type">${escapeText(zone.name)}</div>
              <div style="font-size:12px;color:#a0a0a0;margin-bottom:6px">${escapeText(dept.name)}</div>`;
            if (zone.precinct) popupHtml += `<div class="incident-popup-row"><span class="incident-popup-label">Precinct</span> ${escapeText(zone.precinct)}</div>`;
            if (zone.sector) popupHtml += `<div class="incident-popup-row"><span class="incident-popup-label">Sector</span> ${escapeText(zone.sector)}</div>`;

            if (channels.length > 0) {
              popupHtml += `<div class="incident-popup-recordings"><span class="incident-popup-label">Channels (tap to tune)</span>`;
              for (const ch of channels) {
                popupHtml += `<a href="#" class="zone-tune-link" data-sysid="${shape.system_id}" data-tgid="${ch.tgid}">${escapeText(ch.name)}</a>`;
              }
              popupHtml += '</div>';
            }
            popupHtml += '</div>';

            geoJson.bindPopup(popupHtml);
            geoJson.addTo(geoJsonLayer);

            shape.layer = geoJson;
            shapes.push(shape);
            shapesByKey.set(hash, shape);
          }
        }

      }
      updateShapeStyles();
    } catch (e) {
      console.error('Failed to load layers', e);
    }
  }

  function updateShapeStyles() {
    if (!shapes.length) return;

    // Build tgid -> shapes mapping
    const shapesByTgid: Record<number, Record<number, MapShape[]>> = {};
    for (const shape of shapes) {
      shape.active = false;
      shape.tuned = false;
      shape.playback = false;

      for (const ch of shape.channels) {
        if (isTuned(shape.system_id, ch.tgid)) {
          shape.tuned = true;
        }
        if (!shapesByTgid[shape.system_id]) shapesByTgid[shape.system_id] = {};
        if (!shapesByTgid[shape.system_id][ch.tgid]) shapesByTgid[shape.system_id][ch.tgid] = [];
        shapesByTgid[shape.system_id][ch.tgid].push(shape);
      }
    }

    // Mark active from activity
    for (const item of activityState.activityItems) {
      const sysShapes = shapesByTgid[item.system_id];
      if (sysShapes) {
        const byTgid = sysShapes[item.tgid];
        if (byTgid && item.last_seen_ms < 500) {
          for (const s of byTgid) {
            s.active = true;
          }
        }
      }
    }

    // Mark playback-highlighted shapes
    if (pb.activeSystemId != null && pb.activeTgid != null) {
      const sysShapes = shapesByTgid[pb.activeSystemId];
      if (sysShapes) {
        const byTgid = sysShapes[pb.activeTgid];
        if (byTgid) {
          for (const s of byTgid) {
            s.playback = true;
          }
        }
      }
    }

    // Apply styles
    for (const shape of shapes) {
      if (shape.layer) {
        shape.layer.setStyle(getShapeStyle(shape));
      }
    }
  }
</script>

<div bind:this={mapEl} class="h-full w-full" data-tour="map"></div>
