<script lang="ts">
  import { onMount } from 'svelte';
  import L from 'leaflet';
  import MapControls from './MapControls.svelte';
  import { incidentSymbols } from './incidentSymbols';
  import 'leaflet/dist/leaflet.css';
  import { getAppState } from '../../lib/state/app.svelte';
  import { getActivityState, isSpeaking, isTuned } from '../../lib/state/activity.svelte';
  import { getIncidentsState } from '../../lib/state/incidents.svelte';
  import { getPlaybackState } from '../../lib/state/playback.svelte';
  import { getAircraftState, type Aircraft } from '../../lib/state/aircraft.svelte';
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
    // The heading vector rotates around the reported position.
    const color = ac.type === 'medevac' ? '#ff988d' : ac.type === 'helicopter' ? '#b7e6ff' : '#ffe09c';
    return L.divIcon({
      html: `<svg class="aircraft-marker" width="32" height="32" viewBox="0 0 32 32"
        style="transform: rotate(${Number(ac.track)}deg)" aria-hidden="true">
        <path d="M16 1v10" stroke="${color}" stroke-width="1.5"/>
        <path d="M16 5L25 27L16 22L7 27Z" fill="${color}" stroke="#08141d" stroke-width="4" stroke-linejoin="round" paint-order="stroke"/>
      </svg>`,
      className: '',
      iconSize: [32, 32],
      iconAnchor: [16, 16],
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
      const t = reducedMotion ? 1 : Math.min(elapsed / duration, 1);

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
      for (const [hex, state] of aircraftMarkers) {
        // Check if the aircraft state hasn't been updated in 30s
        // We approximate by checking if startTime is old and animation is done
        if (now - state.startTime > 30_000) {
          aircraftLayer?.removeLayer(state.marker);
          aircraftMarkers.delete(hex);
          const trail = trailLines.get(hex);
          if (trail) trailLayer.removeLayer(trail);
          trailLines.delete(hex);
        }
      }
    }

    if (aircraftMarkers.size) animFrameId = requestAnimationFrame(animateAircraft);
    else animFrameId = 0;
  }

  let zones = $state(true);
  let live = $state(true);
  let ended = $state(true);
  let aircraft = $state(true);
  let zoom = $state(region.zoom);
  const carto = import.meta.env.VITE_CARTO_KEY;
  let streets = $state(!carto);
  const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  const styles = {
    quiet: { color: '#94adbe', weight: 0.85, opacity: 0.42, fillOpacity: 0.018 },
    tuned: { color: 'var(--tuned)', weight: 1, opacity: 0.68, fillOpacity: 0.09 },
    traffic: { color: 'var(--traffic)', weight: 1.7, opacity: 0.95, fillOpacity: 0.20 },
    live: { color: 'var(--live)', weight: 2, opacity: 1, fillOpacity: 0.26 },
    replay: { color: 'var(--replay)', weight: 2, opacity: 1, fillOpacity: 0.23 },
  } satisfies Record<string,L.PathOptions>;
  type ZoneState = keyof typeof styles;
  interface MapShape {
    system: number;
    channels: ChannelInfo[];
    layer: L.GeoJSON;
    state: ZoneState;
  }
  const shapes: MapShape[] = [];

  function getIncidentIcon(incident: Incident & { serious?: boolean }): L.DivIcon {
    const symbol = incident.serious ? 'priority'
      : /aid|medic|low acuity|overdose/i.test(incident.type) ? 'medical'
      : /fire|RED|alarm/i.test(incident.type) ? 'fire' : 'other';
    const { d, fill } = incidentSymbols[symbol];
    return L.divIcon({
      html: `<svg aria-hidden="true" viewBox="-1 -1 26 26" width="28" height="28">
        <path d="${d}" stroke="#08141d" stroke-width="4" stroke-linejoin="round"
          fill="${fill}" paint-order="stroke" />
      </svg>`,
      className: 'incident-marker ' + (incident.active ? 'current' : 'ended'),
      iconSize: [32, 32],
      iconAnchor: [16, 16],
      popupAnchor: [0, -14],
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
      minZoom: 1,
      zoomControl: false,
      zoomAnimation: !reducedMotion,
      fadeAnimation: !reducedMotion,
    });
    map.attributionControl.setPrefix(false);
    map.on('zoomend', () => zoom = map.getZoom());

    const credit = '&copy; <a href="https://www.openstreetmap.org/copyright">OpenStreetMap</a>';
    function addStreets() {
      streets = true;
      L.tileLayer('https://tile.openstreetmap.org/{z}/{x}/{y}.png', {
        attribution: credit,
        maxZoom: 19,
      }).addTo(map);
    }

    if (carto) {
      const layer = L.tileLayer('https://{s}.basemaps.cartocdn.com/dark_all/{z}/{x}/{y}{r}.png?key=' + encodeURIComponent(carto), {
        attribution: credit + ' &copy; <a href="https://carto.com/">CARTO</a>',
        maxZoom: 19,
      });
      // Leaflet finishes the initial view even if every tile was rejected.
      // A single missing tile should never switch providers.
      let receivedTile = false;
      layer.once('tileload', () => { receivedTile = true; });
      layer.once('load', () => {
        if (receivedTile) return;
        // Leaflet still needs its map reference after firing the load event.
        queueMicrotask(() => {
          if (!map.hasLayer(layer)) return;
          layer.remove();
          addStreets();
        });
      });
      layer.addTo(map);
    } else {
      addStreets();
    }

    geoJsonLayer = L.layerGroup().addTo(map);
    incidentLayer = L.layerGroup().addTo(map);
    aircraftLayer = L.layerGroup().addTo(map);
    trailLayer = L.layerGroup().addTo(map);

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
    void activityState.activeChannel;
    void pb.activeSystemId;
    void pb.activeTgid;

    updateShapeStyles();
  });

  $effect(() => {
    if (!map) return;
    function visible(group: L.LayerGroup, show: boolean) {
      if (show) group.addTo(map);
      else group.remove();
    }
    visible(geoJsonLayer, zones);
    visible(aircraftLayer, aircraft);
    visible(trailLayer, aircraft);
  });

  // Update incident markers
  $effect(() => {
    const incidents = incidentsState.incidents;
    if (!map || !incidentLayer) return;

    incidentLayer.clearLayers();

    for (const incident of incidents) {
      if (incident.active ? !live : !ended) continue;
      const enriched = {
        ...incident,
        serious: isIncidentSerious(incident),
      };

      const marker = L.marker([incident.latitude, incident.longitude], {
        icon: getIncidentIcon(enriched),
        title: `${incident.type} · ${incident.address}`,
        riseOnHover: true,
        zIndexOffset: incident.active ? (enriched.serious ? 2000 : 1000) : 0,
      });

      marker.bindTooltip(escapeText(incident.type), { direction: 'top', offset: [0, -14] });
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
          <span class="incident-popup-tag incident-location">${escapeText(incident.address)}</span>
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
          title: ac.label || ac.callsign || ac.hex,
          zIndexOffset: 3000,
        });
        marker.bindTooltip(escapeText(ac.label || ac.callsign || ac.hex), { direction: 'top', offset: [0, -13] });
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

    if (aircraftMarkers.size && !animFrameId) animFrameId = requestAnimationFrame(animateAircraft);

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
      shapes.length = 0;

      for (const { systemId, layer } of layers) {
        for (const dept of Object.values(layer.departments)) {
          for (const zone of dept.zones) {
            const channels: ChannelInfo[] = [];
            if (zone.tgids) {
              for (const tgid of zone.tgids) {
                const ch = sysMap[systemId]?.[tgid];
                if (ch) channels.push(ch);
              }
            }

            const geoJson = L.geoJSON(zone.geometry, { style: styles.quiet });
            geoJson.bindTooltip(escapeText(zone.name), { sticky: true, direction: 'top' });

            // Popup with channel links
            let popupHtml = `<div class="incident-popup">
              <div class="incident-popup-type">${escapeText(zone.name)}</div>
              <div style="font-size:12px;color:#a0a0a0;margin-bottom:6px">${escapeText(dept.name)}</div>`;
            if (zone.precinct) popupHtml += `<div class="incident-popup-row"><span class="incident-popup-label">Precinct</span> ${escapeText(zone.precinct)}</div>`;
            if (zone.sector) popupHtml += `<div class="incident-popup-row"><span class="incident-popup-label">Sector</span> ${escapeText(zone.sector)}</div>`;

            if (channels.length > 0) {
              popupHtml += `<div class="incident-popup-recordings"><span class="incident-popup-label">Tune a channel</span>`;
              for (const ch of channels) {
                popupHtml += `<a href="#" class="zone-tune-link" data-sysid="${systemId}" data-tgid="${ch.tgid}">${escapeText(ch.name)}</a>`;
              }
              popupHtml += '</div>';
            }
            popupHtml += '</div>';

            geoJson.bindPopup(popupHtml);
            geoJson.addTo(geoJsonLayer);

            shapes.push({ system: systemId, channels, layer: geoJson, state: 'quiet' });
          }
        }
      }
      updateShapeStyles();
    } catch (e) {
      console.error('Failed to load layers', e);
    }
  }

  // Activity changes twice a second. Only invalidate paths whose state changed.
  function updateShapeStyles() {
    const now = Date.now();
    const current = activityState.activeChannel;
    for (const shape of shapes) {
      const { system, channels } = shape;
      const replay = system === pb.activeSystemId && channels.some(ch => ch.tgid === pb.activeTgid);
      const tuned = channels.some(ch => isTuned(system, ch.tgid));
      let state: ZoneState = tuned ? 'tuned' : 'quiet';
      for (const ch of channels) {
        if (current.system_id === system && current.tgid === ch.tgid) {
          state = 'live';
          break;
        }
        if (isSpeaking(system, ch.tgid, now)) state = 'traffic';
      }
      if (replay) state = 'replay';
      if (state !== shape.state) {
        shape.layer.setStyle(styles[state]);
        shape.state = state;
      }
    }
  }
</script>

<!-- Leaflet manages the canvas classes after mount. -->
<div class={['radio-map', { streets }]} data-tour="map">
  <div bind:this={mapEl} class="canvas"></div>
  <MapControls
    bind:zones bind:live bind:ended bind:aircraft {zoom} minZoom={1} maxZoom={19}
    changeZoom={step => map.setZoom(zoom + step, { animate: !reducedMotion })}
    reset={() => map.setView(region.center, region.zoom, { animate: !reducedMotion })}
  />
</div>

<style>
  .radio-map {
    --tuned: #69cabb;
    --traffic: #78baff;
    --live: #ff984d;
    --replay: #f4a0ce;
    position: relative;
    width: 100%;
    height: 100%;
    container-type: size;
    isolation: isolate;
  }
  .canvas {
    height: 100%;
    z-index: 0;
    background: #141b21;
    font: 13px system-ui, sans-serif;
  }
  .canvas :global(.leaflet-tile-pane) { filter: brightness(1.24) contrast(0.95) saturate(1.3); }
  .streets :global(.leaflet-tile-pane) { filter: invert(1) hue-rotate(180deg) saturate(0.45) brightness(1.12) contrast(0.88); }
  .canvas :global(.leaflet-interactive) { transition: fill-opacity 160ms, stroke-opacity 160ms; }
  @media (hover: hover) {
    .canvas :global(path.leaflet-interactive:hover) { stroke: #d8f1ff; stroke-opacity: 1; fill-opacity: 0.19; }
  }
  @media (prefers-reduced-motion: reduce) {
    .canvas :global(.leaflet-interactive) { transition: none; }
  }
  .canvas :global(.leaflet-control-attribution) {
    background: #141b21e8; color: #a4b4c1; font-size: 10px; border-radius: 6px 0 0; padding: 3px 7px;
  }
  .canvas :global(.leaflet-control-attribution a) { color: #e0e8ed; }
  .canvas :global(.leaflet-tooltip) {
    background: #141b21;
    color: #f1f6fa;
    border: 1px solid #425767;
    border-radius: 6px;
    font-weight: 600;
    padding: 5px 9px;
  }
  .canvas :global(.leaflet-tooltip-top::before) { border-top-color: #425767; }
</style>
