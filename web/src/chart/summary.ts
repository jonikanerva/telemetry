import type { Point, Series } from 'telemetry-web-api-client';
import { formatDateTimeNear, formatValue } from '../format/format.js';
import { fi } from '../i18n/fi.js';

/** The sentences of the text summary of a chart. */
export function chartSummary(
  series: Series,
  points: readonly Point[],
  gapCount: { readonly count: number; readonly truncated: boolean },
  unit: Series['unit'],
  generatedAtMs: number,
): string[] {
  const sentences: string[] = [];
  const latest = points[points.length - 1];
  if (latest === undefined) {
    sentences.push(fi.chartNoDataInRange);
    if (series.carry_in !== null) {
      sentences.push(
        fi.chartCarryIn(
          formatValue(series.carry_in.last, unit),
          formatDateTimeNear(Date.parse(series.carry_in.at), generatedAtMs),
        ),
      );
    }
  } else {
    const min = Math.min(...points.map((point) => point.min));
    const max = Math.max(...points.map((point) => point.max));
    sentences.push(
      fi.chartSummary(
        formatValue(min, unit),
        formatValue(max, unit),
        formatValue(latest.last, unit),
        formatDateTimeNear(Date.parse(latest.at), generatedAtMs),
      ),
    );
  }
  // A truncated list gives a lower bound, never a total.
  if (gapCount.truncated) {
    sentences.push(fi.chartGapCountAtLeast(gapCount.count));
  } else {
    sentences.push(gapCount.count === 0 ? fi.chartNoGaps : fi.chartGapCount(gapCount.count));
  }
  if (series.excluded.invalid_marker > 0 || series.excluded.not_numeric > 0) {
    sentences.push(fi.chartExcluded(series.excluded.invalid_marker, series.excluded.not_numeric));
  }
  return sentences;
}
