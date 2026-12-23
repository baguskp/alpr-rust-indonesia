import { useEffect, useRef, useState } from 'react';
import { DETECTION_FADE_MS, DETECTION_FLASH_MS, isRecentDetection } from './scan-overlay-utils';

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

export { DETECTION_FADE_MS, DETECTION_FLASH_MS, isRecentDetection } from './scan-overlay-utils';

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
  const [renderedDetection, setRenderedDetection] = useState(
    () => (bbox ? { bbox, plate } : null),
  );
  const [boxVisible, setBoxVisible] = useState(Boolean(bbox));
  const [toastPlate, setToastPlate] = useState<string | null>(null);
  const [toastVisible, setToastVisible] = useState(false);
  const boxFadeTimer = useRef<number | null>(null);
  const toastHideTimer = useRef<number | null>(null);
  const toastRemoveTimer = useRef<number | null>(null);

  useEffect(() => {
    if (boxFadeTimer.current !== null) window.clearTimeout(boxFadeTimer.current);
    if (bbox) {
      setRenderedDetection({ bbox, plate });
      setBoxVisible(true);
      return;
    }

    setBoxVisible(false);
    boxFadeTimer.current = window.setTimeout(() => {
      setRenderedDetection(null);
      boxFadeTimer.current = null;
    }, DETECTION_FADE_MS);
    return () => {
      if (boxFadeTimer.current !== null) window.clearTimeout(boxFadeTimer.current);
    };
  }, [bbox, plate]);

  useEffect(() => {
    if (toastHideTimer.current !== null) window.clearTimeout(toastHideTimer.current);
    if (toastRemoveTimer.current !== null) window.clearTimeout(toastRemoveTimer.current);

    const timestamp = detectionKey?.split('|')[0];
    if (!timestamp || !isRecentDetection(timestamp)) {
      setToastVisible(false);
      toastRemoveTimer.current = window.setTimeout(() => {
        setToastPlate(null);
        toastRemoveTimer.current = null;
      }, DETECTION_FADE_MS);
      return () => {
        if (toastRemoveTimer.current !== null) window.clearTimeout(toastRemoveTimer.current);
      };
    }

    setToastPlate(plate ?? '');
    setToastVisible(true);
    toastHideTimer.current = window.setTimeout(() => {
      setToastVisible(false);
      toastRemoveTimer.current = window.setTimeout(() => {
        setToastPlate(null);
        toastRemoveTimer.current = null;
      }, DETECTION_FADE_MS);
    }, DETECTION_FLASH_MS);
    return () => {
      if (toastHideTimer.current !== null) window.clearTimeout(toastHideTimer.current);
      if (toastRemoveTimer.current !== null) window.clearTimeout(toastRemoveTimer.current);
    };
  }, [detectionKey, plate]);

  const boxStyle = renderedDetection
    ? {
        left: `${renderedDetection.bbox[0]}%`,
        top: `${renderedDetection.bbox[1]}%`,
        width: `${Math.max(0, renderedDetection.bbox[2] - renderedDetection.bbox[0])}%`,
        height: `${Math.max(0, renderedDetection.bbox[3] - renderedDetection.bbox[1])}%`,
      }
    : undefined;

  return (
    <div className="pointer-events-none absolute inset-0 overflow-hidden" aria-hidden="true">
      {boxStyle && (
        <div
          className={`absolute rounded border-2 border-cyan-300 shadow-[0_0_14px_3px_rgba(103,232,249,0.8)] transition-opacity duration-500 ease-out ${boxVisible ? 'opacity-100' : 'opacity-0'}`}
          style={boxStyle}
        />
      )}
      <div className="absolute rounded-md border border-emerald-300/60" style={roiStyle(roi)} />
      {toastPlate !== null && (
        <span
          className={`absolute left-1/2 top-3 -translate-x-1/2 rounded-full bg-emerald-400/90 px-2.5 py-1 text-[10px] font-bold uppercase tracking-wider text-slate-950 shadow-lg transition-opacity duration-500 ease-out ${toastVisible ? 'opacity-100' : 'opacity-0'}`}
        >
          Plat {toastPlate ? `${toastPlate} ` : ''}terdeteksi
        </span>
      )}
    </div>
  );
}
