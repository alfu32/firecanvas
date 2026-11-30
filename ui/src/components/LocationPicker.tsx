/**
 * The editor of a location property: the chosen place and a map to pick it on
 * (D-041). Tiles and search come from OpenStreetMap through the backend; a
 * search runs only when asked for.
 */

import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";

import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { asPlace, MAX_ZOOM, MIN_ZOOM, type Place, toPixels, toPlace, visibleTiles, type Tile } from "@/map/mercator";

const WIDTH = 640;
const HEIGHT = 384;

const coordinates = (p: Place) => `${p.lat.toFixed(4)}, ${p.lon.toFixed(4)}`;

export function LocationProp({ value, onCommit }: { value: unknown; onCommit: (v: Place | null) => void }) {
  const [open, setOpen] = useState(false);
  const place = asPlace(value);
  return (
    <div className="flex flex-col gap-1">
      {place && (
        <div className="text-xs">
          <div className="break-words">{place.name || "Chosen place"}</div>
          <div className="font-mono text-[11px] text-muted-foreground">{coordinates(place)}</div>
        </div>
      )}
      <div className="flex gap-1">
        <Button size="sm" variant="outline" className="h-7 text-xs" onClick={() => setOpen(true)}>
          {place ? "Change on the map…" : "Pick on the map…"}
        </Button>
        {place && (
          <Button size="sm" variant="ghost" className="h-7 text-xs" onClick={() => onCommit(null)}>
            Clear
          </Button>
        )}
      </div>
      {open && (
        <MapDialog
          start={place}
          onClose={() => setOpen(false)}
          onPick={(p) => {
            setOpen(false);
            onCommit(p);
          }}
        />
      )}
    </div>
  );
}

function MapTile({ tile }: { tile: Tile }) {
  const [source, setSource] = useState<string | null>(null);
  const [failed, setFailed] = useState("");
  useEffect(() => {
    let live = true;
    // a short pause: tiles passed while zooming are not asked for
    const timer = setTimeout(() => {
      invoke<string>("map_tile", { z: tile.z, x: tile.x, y: tile.y })
        .then((data) => live && setSource(data))
        .catch((e) => live && setFailed(String(e)));
    }, 150);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [tile.z, tile.x, tile.y]);
  return (
    <div className="absolute size-64" style={{ left: tile.left, top: tile.top }} title={failed}>
      {source ? <img src={source} alt="" draggable={false} className="size-64" /> : null}
    </div>
  );
}

function MapDialog({ start, onPick, onClose }: { start: Place | null; onPick: (p: Place) => void; onClose: () => void }) {
  const [zoom, setZoom] = useState(start ? 13 : 2);
  const [center, setCenter] = useState(() => toPlace(toPixels(start?.lat ?? 30, start?.lon ?? 10, 2), 2));
  const [chosen, setChosen] = useState<Place | null>(start);
  const [query, setQuery] = useState("");
  const [found, setFound] = useState<Place[] | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const drag = useRef<{ x: number; y: number; moved: boolean } | null>(null);
  const view = useRef<HTMLDivElement>(null);

  const middle = toPixels(center.lat, center.lon, zoom);

  /** Zoom keeping the point under (dx, dy) from the middle where it is. */
  const zoomBy = useCallback(
    (step: number, dx = 0, dy = 0) => {
      const next = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, zoom + step));
      if (next === zoom) return;
      const scale = 2 ** (next - zoom);
      setCenter(toPlace({ x: (middle.x + dx) * scale - dx, y: (middle.y + dy) * scale - dy }, next));
      setZoom(next);
    },
    [zoom, middle.x, middle.y],
  );

  const offset = (ev: { clientX: number; clientY: number }) => {
    const box = view.current!.getBoundingClientRect();
    return { dx: ev.clientX - box.left - box.width / 2, dy: ev.clientY - box.top - box.height / 2 };
  };

  const search = () => {
    if (!query.trim() || busy) return;
    setBusy(true);
    setError("");
    invoke<Place[]>("map_search", { query })
      .then(setFound)
      .catch((e) => setError(String(e)))
      .finally(() => setBusy(false));
  };

  const show = (p: Place) => {
    setChosen(p);
    setCenter({ lat: p.lat, lon: p.lon });
    setZoom(13);
    setFound(null);
  };

  const use = async () => {
    if (!chosen) return;
    let name = chosen.name;
    if (!name) {
      setBusy(true);
      // without a name the coordinates still say where it is
      name = await invoke<string>("map_reverse", { lat: chosen.lat, lon: chosen.lon }).catch(() => "");
    }
    onPick({ name, lat: Number(chosen.lat.toFixed(5)), lon: Number(chosen.lon.toFixed(5)) });
  };

  const pin = chosen && toPixels(chosen.lat, chosen.lon, zoom);

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="w-[680px] max-w-[calc(100vw-2rem)] sm:max-w-[680px]">
        <DialogHeader>
          <DialogTitle>Pick a location</DialogTitle>
          <DialogDescription>
            Click the map, or search and press Enter. The search and the map are fetched from OpenStreetMap.
          </DialogDescription>
        </DialogHeader>
        <div className="relative">
          <Input
            aria-label="Search for a place"
            placeholder="Town, street or address — press Enter"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && search()}
          />
          {found && (
            <ul className="absolute z-20 mt-1 max-h-56 w-full overflow-auto rounded-md border bg-popover text-xs shadow-md">
              {found.length === 0 && <li className="px-2 py-1.5 text-muted-foreground">Nothing found</li>}
              {found.map((p) => (
                <li key={`${p.lat},${p.lon}`}>
                  <button type="button" className="w-full px-2 py-1.5 text-left hover:bg-muted" onClick={() => show(p)}>
                    {p.name}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
        <div
          ref={view}
          className="relative cursor-crosshair touch-none overflow-hidden rounded-md border bg-muted select-none"
          style={{ width: "100%", maxWidth: WIDTH, height: HEIGHT }}
          onPointerDown={(e) => {
            drag.current = { x: e.clientX, y: e.clientY, moved: false };
            e.currentTarget.setPointerCapture(e.pointerId);
          }}
          onPointerMove={(e) => {
            const d = drag.current;
            if (!d) return;
            const dx = e.clientX - d.x, dy = e.clientY - d.y;
            if (!d.moved && Math.hypot(dx, dy) < 4) return;
            drag.current = { x: e.clientX, y: e.clientY, moved: true };
            setCenter(toPlace({ x: middle.x - dx, y: middle.y - dy }, zoom));
          }}
          onPointerUp={(e) => {
            const d = drag.current;
            drag.current = null;
            if (!d || d.moved) return;
            const { dx, dy } = offset(e);
            setChosen({ name: "", ...toPlace({ x: middle.x + dx, y: middle.y + dy }, zoom) });
            setFound(null);
          }}
          onWheel={(e) => {
            const { dx, dy } = offset(e);
            zoomBy(e.deltaY < 0 ? 1 : -1, dx, dy);
          }}
        >
          <div className="pointer-events-none absolute left-1/2 top-1/2" style={{ marginLeft: -WIDTH / 2, marginTop: -HEIGHT / 2 }}>
            {visibleTiles(middle, zoom, WIDTH, HEIGHT).map((t) => (
              <MapTile key={t.key} tile={t} />
            ))}
          </div>
          {pin && (
            <svg
              className="pointer-events-none absolute"
              width="28" height="36" viewBox="0 0 28 36"
              style={{ left: `calc(50% + ${pin.x - middle.x - 14}px)`, top: `calc(50% + ${pin.y - middle.y - 35}px)` }}
            >
              <path d="M14 35S2 22 2 13a12 12 0 0 1 24 0c0 9-12 22-12 22z" fill="#dc2626" stroke="#fff" strokeWidth="2" />
              <circle cx="14" cy="13" r="4" fill="#fff" />
            </svg>
          )}
          <div className="absolute right-1 top-1 flex flex-col gap-1" onPointerDown={(e) => e.stopPropagation()} onPointerUp={(e) => e.stopPropagation()}>
            <Button size="sm" variant="secondary" className="size-7 p-0" aria-label="Zoom in" onClick={() => zoomBy(1)}>+</Button>
            <Button size="sm" variant="secondary" className="size-7 p-0" aria-label="Zoom out" onClick={() => zoomBy(-1)}>−</Button>
          </div>
          <span className="absolute bottom-0 right-0 bg-white/85 px-1 text-[10px] text-slate-700">
            © OpenStreetMap contributors · openstreetmap.org/copyright
          </span>
        </div>
        {error && <p className="text-xs text-destructive">{error}</p>}
        <div className="flex items-center justify-between gap-2">
          <span className="min-w-0 truncate text-xs text-muted-foreground">
            {chosen ? chosen.name || coordinates(chosen) : "No place chosen yet"}
          </span>
          <div className="flex gap-2">
            <Button variant="ghost" onClick={onClose}>Cancel</Button>
            <Button disabled={!chosen || busy} onClick={() => void use()}>Use this place</Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
