-- Read-only pilot preflight for one installation. Return counts only.
-- These are upper bounds before readiness, losses, or training exclusions.
WITH signals AS MATERIALIZED (
    SELECT created_at AS t, field, int_value AS v, float_value AS x
    FROM raw.vehicle_signal
    WHERE created_at BETWEEN now() - interval '2160 hours' AND now()
      AND (field IN (5, 158)
           OR (field = 10 AND value_type = 9 AND int_value BETWEEN 2 AND 5)
           OR (field = 179 AND value_type = 32 AND int_value BETWEEN 1 AND 6))
), states AS (
    SELECT t, field, CASE WHEN field = 10 THEN v <> 2 ELSE v = 4 END AS active
    FROM signals WHERE field IN (10, 179)
), changes AS (
    SELECT *, lag(active, 1, false) OVER (PARTITION BY field ORDER BY t) AS previous
    FROM states
), periods AS (
    SELECT field, t, active, lead(t) OVER (PARTITION BY field ORDER BY t) AS finish
    FROM changes WHERE active <> previous
), spans AS (
    SELECT p.*, a.x - b.x AS kwh, (y.x - x.x) * 1.609344 AS km
    FROM periods p
    LEFT JOIN signals a ON a.t = p.t AND a.field = 158
    LEFT JOIN signals b ON b.t = p.finish AND b.field = 158
    LEFT JOIN signals x ON x.t = p.t AND x.field = 5
    LEFT JOIN signals y ON y.t = p.finish AND y.field = 5
), drives AS (
    SELECT * FROM spans WHERE field = 10 AND active
), discharges AS (
    SELECT * FROM spans p
    WHERE field = 179 AND NOT active AND finish IS NOT NULL
      AND (finish > t + interval '1 hour' OR EXISTS (
          SELECT FROM signals s WHERE s.t BETWEEN p.t AND p.finish
            AND ((s.field = 179 AND v = 1) OR (s.field = 10 AND v <> 2))
      ))
)
SELECT (SELECT count(finish) FROM drives) AS completed_drives,
       (SELECT count(*) FROM drives WHERE finish IS NOT NULL AND km IS NULL) AS missing_distance,
       (SELECT count(*) FROM drives WHERE km >= 50 AND kwh IS NOT NULL) AS sustained_exact,
       count(*) AS discharge_windows, count(kwh) AS exact_energy,
       count(*) FILTER (WHERE kwh IS NOT NULL AND EXISTS (
           SELECT FROM drives d WHERE d.t >= p.t AND d.finish <= p.finish AND d.km > 0
       ) AND NOT EXISTS (
           SELECT FROM drives d WHERE d.t < p.finish AND (d.finish IS NULL OR d.finish > p.t)
             AND (d.t < p.t OR d.finish IS NULL OR d.finish > p.finish OR d.km IS NULL OR d.km < 0)
       )) AS aligned_windows
FROM discharges p;
