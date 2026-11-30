/** Web Mercator: places as pixels of the map at a zoom level (256 px tiles). */

export const TILE = 256;
export const MIN_ZOOM = 1;
export const MAX_ZOOM = 19;
/** The projection ends here, north and south. */
export const MAX_LAT = 85.0511;

export interface Point {
  x: number;
  y: number;
}

export interface Place {
  name: string;
  lat: number;
  lon: number;
}

const clamp = (v: number, low: number, high: number) => Math.min(high, Math.max(low, v));

export function toPixels(lat: number, lon: number, zoom: number): Point {
  const size = TILE * 2 ** zoom;
  const sin = Math.sin((clamp(lat, -MAX_LAT, MAX_LAT) * Math.PI) / 180);
  return {
    x: ((lon + 180) / 360) * size,
    y: (0.5 - Math.log((1 + sin) / (1 - sin)) / (4 * Math.PI)) * size,
  };
}

/** The place at a pixel; the map repeats east and west. */
export function toPlace({ x, y }: Point, zoom: number): { lat: number; lon: number } {
  const size = TILE * 2 ** zoom;
  const lon = ((((x / size) % 1) + 1) % 1) * 360 - 180;
  const n = Math.PI * (1 - (2 * clamp(y, 0, size)) / size);
  return { lat: (Math.atan(Math.sinh(n)) * 180) / Math.PI, lon };
}

export interface Tile {
  key: string;
  z: number;
  x: number;
  y: number;
  /** Where its top left corner goes in the view. */
  left: number;
  top: number;
}

/** The tiles a view of `width` × `height` centred on `center` shows. */
export function visibleTiles(center: Point, zoom: number, width: number, height: number): Tile[] {
  const count = 2 ** zoom;
  const left = center.x - width / 2, top = center.y - height / 2;
  const tiles: Tile[] = [];
  for (let row = Math.floor(top / TILE); row * TILE < top + height; row++) {
    if (row < 0 || row >= count) continue;
    for (let col = Math.floor(left / TILE); col * TILE < left + width; col++) {
      const x = ((col % count) + count) % count;
      tiles.push({
        key: `${zoom}/${col}/${row}`,
        z: zoom, x, y: row,
        left: Math.round(col * TILE - left),
        top: Math.round(row * TILE - top),
      });
    }
  }
  return tiles;
}

/** The value of a location property, if it is one. */
export function asPlace(value: unknown): Place | null {
  const p = value as Partial<Place> | null;
  if (!p || typeof p.lat !== "number" || typeof p.lon !== "number") return null;
  return { name: typeof p.name === "string" ? p.name : "", lat: p.lat, lon: p.lon };
}
