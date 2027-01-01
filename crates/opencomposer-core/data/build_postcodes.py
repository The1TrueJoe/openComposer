"""Builds postcodes.tsv.gz, openComposer's offline postcode table, from GeoNames' free data.

Usage: python3 build_postcodes.py <dir>   (dir holds US.txt, CA.txt, GB.txt, AU.txt, NZ.txt from
https://download.geonames.org/export/zip/ and cities15000.txt from
https://download.geonames.org/export/dump/, all CC BY 4.0, GeoNames, www.geonames.org)

One row per postcode: country, postcode, place, region, latitude and longitude (two decimals,
about a kilometre, plenty for sunrise and sunset), and the time zone of the nearest town of
15,000 or more in the same country (a suggestion: near a zone's edge, check it). The first line
lists the zones; rows name them by index. Standard library only.
"""
import gzip, math, os, sys

COUNTRIES = ["US", "CA", "GB", "AU", "NZ"]

def main(src):
    cities = {}
    with open(os.path.join(src, "cities15000.txt"), encoding="utf-8") as f:
        for line in f:
            c = line.rstrip("\n").split("\t")
            if c[8] in COUNTRIES and c[17]:
                cities.setdefault(c[8], []).append((float(c[4]), float(c[5]), c[17]))
    zones, rows = [], []
    for cc in COUNTRIES:
        grid = {}
        for lat, lon, tz in cities[cc]:
            grid.setdefault((int(lat), int(lon)), []).append((lat, lon, tz))
        def nearest(lat, lon):
            best, r = None, 1
            while best is None or r <= 3:
                for i in range(int(lat) - r, int(lat) + r + 1):
                    for j in range(int(lon) - r, int(lon) + r + 1):
                        for clat, clon, tz in grid.get((i, j), []):
                            d = (clat - lat) ** 2 + ((clon - lon) * math.cos(math.radians(lat))) ** 2
                            if best is None or d < best[0]:
                                best = (d, tz)
                r += 1
                if r > 12:
                    break
            if best is None:  # far from any town (islands, territories): the nearest anywhere in the country
                best = min(((clat - lat) ** 2 + (clon - lon) ** 2, tz) for clat, clon, tz in cities[cc])
            return best[1]
        seen = set()
        with open(os.path.join(src, f"{cc}.txt"), encoding="utf-8") as f:
            for line in f:
                c = line.rstrip("\n").split("\t")
                code, place, region = c[1].strip(), c[2].strip(), (c[4] or c[3]).strip()
                if not code or code in seen or not c[9] or not c[10]:
                    continue
                seen.add(code)
                lat, lon = float(c[9]), float(c[10])
                tz = nearest(lat, lon)
                if tz not in zones:
                    zones.append(tz)
                rows.append("\t".join([cc, code, place, region, f"{lat:.2f}", f"{lon:.2f}", str(zones.index(tz))]))
    out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "postcodes.tsv.gz")
    with gzip.GzipFile(out, "wb", compresslevel=9, mtime=0) as g:
        g.write(("\t".join(zones) + "\n" + "\n".join(rows) + "\n").encode("utf-8"))
    print(f"{len(rows)} postcodes, {len(zones)} zones, {os.path.getsize(out)} bytes")

if __name__ == "__main__":
    main(sys.argv[1])
