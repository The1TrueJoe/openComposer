# Third-party data

openComposer ships with data made by others. This file says what it is, where it came from and
its license.

## Postcode table

`crates/opencomposer-core/data/postcodes.tsv.gz` is openComposer's offline postcode table: the
place, region, coordinates (to two decimals) and a suggested time zone for postcodes in the
United States, Canada, the United Kingdom, Australia and New Zealand. Project settings use it to
fill in a project's location without asking any outside service.

It is built by `crates/opencomposer-core/data/build_postcodes.py` from
[GeoNames](https://www.geonames.org/) data:

- the postal code files `US.zip`, `CA.zip`, `GB.zip`, `AU.zip` and `NZ.zip` from
  <https://download.geonames.org/export/zip/>, and
- `cities15000.zip` from <https://download.geonames.org/export/dump/>, for the time zone of the
  nearest town.

GeoNames data is licensed under the
[Creative Commons Attribution 4.0 License](https://creativecommons.org/licenses/by/4.0/).
openComposer's table is changed from the original: rows are trimmed to the fields above and
coordinates are rounded, and the time zone is the nearest town's rather than part of the
postal data. GeoNames gives its data "as is", without warranty.

For its United Kingdom data GeoNames notes: Contains Royal Mail data © Royal Mail copyright and
database right 2026.
The Canadian rows give the first three characters of each postal code only, and the United
Kingdom rows the outward code (district) only, as GeoNames' free files do.
