import { useEffect, useState } from 'react';
import { DETECTION_FLASH_MS, isRecentDetection } from './scan-overlay-utils';

function roiStyle(roi?: string | null): React.CSSProperties {
  const values = (roi ?? '').split(',').map((value) => Number(value.trim()));
  if (values.length !== 4 || values.some((value) => !Number.isFinite(value))) {
    return { inset: 0 };
  }
  const [x1, y1, x2, y2] = values;
  return {
    left: `${Math.max(0, Math.min(100, x1))}%`,
    top: `${Math.max(0, Math.min(100, y1))}%`,
    width: `${Math.max(0, Math.min(100, x2) - Math.max(0, x1))}%`,
    height: `${Math.max(0, Math.min(100, y2) - Math.max(0, y1))}%`,
  };
}

export { DETECTION_FLASH_MS, isRecentDetection } from './scan-overlay-utils';

export default function ScanOverlay({
  roi,
  detectionKey,
  plate,
  bbox,
}: {
  roi?: string | null;
  detectionKey?: string | null;
  plate?: string | null;
  bbox?: [number, number, number, number];
}) {
  const [detected, setDetected] = useState(false);

  useEffect(() => {
    if (!detectionKey) return;
    const timestamp = detectionKey.split('|')[0];
    if (!isRecentDetection(timestamp)) return;

    setDetected(true);
    const timeout = window.setTimeout(() => setDetected(false), DETECTION_FLASH_MS);
    return () => window.clearTimeout(timeout);
  }, [detectionKey]);

  const boxStyle = bbox
    ? {
        left: `${bbox[0]}%`,
        top: `${bbox[1]}%`,
        width: `${Math.max(0, bbox[2] - bbox[0])}%`,
        height: `${Math.max(0, bbox[3] - bbox[1])}%`,
      }
    : undefined;

  return (
    <div className="pointer-events-none absolute inset-0 overflow-hidden" aria-hidden="true">
      {boxStyle && (
        <div className="absolute rounded border-2 border-cyan-300 shadow-[0_0_14px_3px_rgba(103,232,249,0.8)] transition-all duration-150" style={boxStyle} />
      )}
      <div className="absolute rounded-md border border-emerald-300/60" style={roiStyle(roi)} />
      {detected && (
        <span className="absolute left-1/2 top-3 -translate-x-1/2 rounded-full bg-emerald-400/90 px-2.5 py-1 text-[10px] font-bold uppercase tracking-wider text-slate-950 shadow-lg">
          Plat {plate ? `${plate} ` : ''}terdeteksi
        </span>
      )}
    </div>
  );
}
