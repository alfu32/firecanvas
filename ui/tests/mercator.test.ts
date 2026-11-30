import { describe, expect, test } from "bun:test";

import { asPlace, toPixels, toPlace, visibleTiles } from "../src/map/mercator";

describe("map projection", () => {
  test("places round trip through pixels", () => {
    expect(toPixels(0, 0, 0)).toEqual({ x: 128, y: 128 });
    for (const [lat, lon] of [[46.77, 23.59], [-33.9, 151.2], [64.1, -21.9]]) {
      const back = toPlace(toPixels(lat, lon, 12), 12);
      expect(back.lat).toBeCloseTo(lat, 6);
      expect(back.lon).toBeCloseTo(lon, 6);
    }
    // a step past the date line comes out on the other side
    expect(toPlace({ x: 257, y: 128 }, 0).lon).toBeCloseTo(-178.6, 0);
  });

  test("a view asks only for the tiles it shows", () => {
    const tiles = visibleTiles(toPixels(0, 0, 3), 3, 512, 256);
    expect(tiles.map((t) => `${t.x},${t.y}`)).toEqual(["3,3", "4,3", "3,4", "4,4"]);
    expect(tiles[0]).toMatchObject({ left: 0, top: -128 });
    // wraps east and west, ends north and south
    const world = visibleTiles(toPixels(0, 180, 1), 1, 512, 1024);
    expect(new Set(world.map((t) => `${t.x},${t.y}`))).toEqual(new Set(["0,0", "1,0", "0,1", "1,1"]));
  });

  test("reads a location value", () => {
    expect(asPlace({ lat: 1, lon: 2 })).toEqual({ name: "", lat: 1, lon: 2 });
    expect(asPlace(null)).toBeNull();
    expect(asPlace({ lat: "1", lon: 2 })).toBeNull();
  });
});
