-- The SQL-standard body binds relations in the migration schema at
-- definition time. No caller-supplied relation or field name is resolved.
CREATE FUNCTION drive_positions(departure timestamptz, arrival timestamptz)
RETURNS TABLE (measured_at timestamptz, latitude double precision, longitude double precision)
LANGUAGE SQL STABLE STRICT SECURITY DEFINER
BEGIN ATOMIC
    -- One vehicle only. Gear (10), ShiftState (9), P (2), R/N/D (3..5).
    -- The predecessor may be missing at the start of recorded history.
    WITH target AS (
        SELECT (SELECT id FROM vehicle) AS id
        WHERE isfinite(departure) AND isfinite(arrival)
          AND departure < arrival AND arrival - departure <= interval '720 hours'
          AND arrival < statement_timestamp()
    )
    SELECT s.created_at, s.latitude, s.longitude
    FROM target AS v
    JOIN vehicle_signal AS s ON s.vehicle_id = v.id
    WHERE s.field = 21 AND s.created_at BETWEEN departure AND arrival
      AND EXISTS (
          SELECT FROM vehicle_signal AS g
          WHERE g.vehicle_id = v.id AND g.field = 10 AND g.value_type = 9
            AND g.created_at = departure AND g.int_value IN (3, 4, 5)
      )
      AND coalesce((
          SELECT g.int_value = 2 FROM vehicle_signal AS g
          WHERE g.vehicle_id = v.id AND g.field = 10 AND g.value_type = 9
            AND g.int_value IN (2, 3, 4, 5) AND g.created_at < departure
          ORDER BY g.created_at DESC LIMIT 1
      ), true)
      AND arrival = (
          SELECT g.created_at FROM vehicle_signal AS g
          WHERE g.vehicle_id = v.id AND g.field = 10 AND g.value_type = 9
            AND g.int_value = 2 AND g.created_at > departure AND g.created_at <= arrival
          ORDER BY g.created_at LIMIT 1
      )
    -- Keep invalid markers (both coordinates null) as breaks. The last
    -- row beyond the display limit lets the server detect truncation.
    ORDER BY s.created_at LIMIT 20001;
END;

ALTER FUNCTION drive_positions(timestamptz, timestamptz)
    SET search_path = pg_catalog, pg_temp;
REVOKE ALL ON FUNCTION drive_positions(timestamptz, timestamptz) FROM PUBLIC;
