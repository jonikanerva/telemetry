# Boundaries for place names

`boundaries.txt` holds the areas that name the ends of a drive (ADR 0022).
It is a modified copy of four open data sets. All have the licence
[Creative Commons Attribution 4.0](https://creativecommons.org/licenses/by/4.0/).

| Source and credit | Layer | Version | Areas |
| ----------------- | ----- | ------- | ----- |
| [Helsingin kaupunginosat](https://hri.fi/data/fi/dataset/helsingin-kaupunginosat). Helsingin kaupunkiympäristön toimiala / Kaupunkimittauspalvelut | `avoindata:Kaupunginosajako` of <https://kartta.hel.fi/ws/geoserver/avoindata/wfs> | Continuously updated. Read on 26 December 2026 | 60 |
| [Espoon kaupunginosat](https://hri.fi/data/fi/dataset/espoon-kaupunginosat). Espoon kaupungin kaupunkiympäristön toimiala / Kaupunkitekniikan keskus | `GIS:Kaupunginosat` of <https://kartat.espoo.fi/teklaogcweb/wfs.ashx> | No version. Read on 26 December 2026 | 56 |
| [Vantaan kaupunginosat](https://hri.fi/data/fi/dataset/vantaan-kaupunginosat). Vantaan kaupunki / Kiinteistöt ja tilat | `indeksit:kaupunginosat` of <https://gis.vantaa.fi/geoserver/wfs> | No version. Read on 26 December 2026 | 61 |
| Kuntapohjaiset tilastointialueet. Lähde: Tilastokeskus ([terms](https://stat.fi/fi/tietoa-meista/tutustu-tilastokeskukseen/lainsaadanto/kayttoehdot)) | `tilastointialueet:kunta1000k_2026` of <https://geo.stat.fi/geoserver/tilastointialueet/wfs> | Municipalities of 2026, 1:1 000 000 | 305 |

The city licences are those of the Helsinki Region Infoshare records.

## Changes to the sources

- Coordinates are WGS 84. The lines are simplified to 4 m for districts
  and 60 m for municipalities. An Espoo arc becomes its three points.
- Helsinki, Espoo, and Vantaa have districts only, so the municipality
  list omits them.
- Helsinki and Espoo names change from capitals to normal case. Åland's
  capital has only its Finnish name.

## Format

Each line is `D|name|rings` for a district or `M|name|rings` for a
municipality. A semicolon separates rings. A ring starts with a longitude
and a latitude in 0.00001 degrees. Each further pair is the difference
from the pair before it. The even-odd rule applies to all rings of an area.

## Regenerate

Do this when a municipality or a district changes. Change the layer year in
the script first.

```sh
node scripts/area-boundaries.mjs crates/domain/src/area/boundaries.txt
```

The script needs the network and stops when a source is missing or has a
position outside Finland. It reads public layers only. Review the names in
the diff, update the versions and counts above, and run the tests of this
module. The application never makes these requests.
