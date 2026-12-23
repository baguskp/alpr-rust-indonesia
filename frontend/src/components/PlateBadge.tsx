import { formatPlateBadge } from '@/lib/plate-badge-utils';

const SIZES = {
  sm: {
    box: 'min-w-14 rounded-md border-2 px-1.5 py-1',
    label: 'hidden',
    text: 'text-xs',
  },
  md: {
    box: 'min-w-24 rounded-lg border-[3px] px-2.5 py-1.5',
    label: 'text-[6px]',
    text: 'text-base sm:text-lg',
  },
  lg: {
    box: 'min-w-32 rounded-xl border-4 px-3.5 py-2 sm:min-w-44',
    label: 'text-[7px] sm:text-[8px]',
    text: 'text-xl sm:text-2xl',
  },
} as const;

export default function PlateBadge({
  plate,
  size = 'md',
  className = '',
}: {
  plate?: string | null;
  size?: keyof typeof SIZES;
  className?: string;
}) {
  const text = formatPlateBadge(plate ?? '');
  const style = SIZES[size];
  return (
    <div
      className={`pointer-events-none inline-flex flex-col items-center justify-center border-[#0b3b75] bg-gradient-to-b from-white via-slate-50 to-slate-200 text-[#0b3b75] shadow-[0_3px_14px_rgba(0,0,0,0.45)] ring-1 ring-white/70 ${style.box} ${className}`}
    >
      <span className={`font-semibold uppercase leading-none tracking-[0.22em] ${style.label}`}>
        Plat Nomor
      </span>
      <span className={`mt-0.5 whitespace-nowrap font-mono font-black leading-none tracking-[0.1em] ${style.text}`}>
        {text}
      </span>
    </div>
  );
}
