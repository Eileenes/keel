// Keel 原创「破浪船首与深潜龙骨」矢量 Logo 组件（去字母化，钛银 + 深海蓝，useId 隔离渐变 ID）
import { useId } from 'react';

interface KeelLogoProps {
  /** tile: 深海黑曜石圆角底座；mark: 纯透明船首龙骨标志 */
  variant?: 'tile' | 'mark';
  /** 像素尺寸（宽=高） */
  size?: number;
  className?: string;
}

export function KeelLogo({
  variant = 'tile',
  size = 22,
  className = '',
}: KeelLogoProps) {
  const uid = useId().replace(/:/g, '');
  const bgId = `keel-bg-${uid}`;
  const glowId = `keel-glow-${uid}`;
  const rimId = `keel-rim-${uid}`;
  const clipId = `keel-clip-${uid}`;
  const leftId = `keel-left-${uid}`;
  const rightId = `keel-right-${uid}`;
  const centerId = `keel-center-${uid}`;

  if (variant === 'mark') {
    return (
      <svg
        width={size}
        height={size}
        viewBox="0 0 512 512"
        fill="none"
        xmlns="http://www.w3.org/2000/svg"
        className={className}
        aria-hidden="true"
      >
        <defs>
          <linearGradient id={leftId} x1="60" y1="48" x2="226" y2="390" gradientUnits="userSpaceOnUse">
            <stop offset="0%" stopColor="#ffffff" />
            <stop offset="55%" stopColor="#dce4ef" />
            <stop offset="100%" stopColor="#8b9cb3" />
          </linearGradient>
          <linearGradient id={rightId} x1="452" y1="48" x2="286" y2="390" gradientUnits="userSpaceOnUse">
            <stop offset="0%" stopColor="#bae6fd" />
            <stop offset="40%" stopColor="#38bdf8" />
            <stop offset="100%" stopColor="#1d4ed8" />
          </linearGradient>
          <linearGradient id={centerId} x1="256" y1="196" x2="256" y2="466" gradientUnits="userSpaceOnUse">
            <stop offset="0%" stopColor="#e0f2fe" />
            <stop offset="40%" stopColor="#38bdf8" />
            <stop offset="100%" stopColor="#1e40af" />
          </linearGradient>
        </defs>
        <path
          d="M 236 48 C 154 126 92 224 62 346 L 138 378 C 162 292 196 220 236 166 Z"
          fill={`url(#${leftId})`}
        />
        <path
          d="M 276 48 C 358 126 420 224 450 346 L 374 378 C 350 292 316 220 276 166 Z"
          fill={`url(#${rightId})`}
        />
        <path d="M 256 200 L 298 296 L 256 466 L 214 296 Z" fill={`url(#${centerId})`} />
        <path d="M 256 200 L 256 466 L 214 296 Z" fill="#ffffff" fillOpacity="0.28" />
      </svg>
    );
  }

  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 512 512"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      className={className}
      aria-hidden="true"
    >
      <defs>
        <linearGradient id={bgId} x1="40" y1="0" x2="472" y2="512" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#1b2436" />
          <stop offset="50%" stopColor="#0f1522" />
          <stop offset="100%" stopColor="#070a11" />
        </linearGradient>
        <radialGradient
          id={glowId}
          cx="0"
          cy="0"
          r="1"
          gradientUnits="userSpaceOnUse"
          gradientTransform="translate(256 240) rotate(90) scale(230 230)"
        >
          <stop offset="0%" stopColor="#38bdf8" stopOpacity="0.32" />
          <stop offset="55%" stopColor="#2563eb" stopOpacity="0.12" />
          <stop offset="100%" stopColor="#1d4ed8" stopOpacity="0" />
        </radialGradient>
        <linearGradient id={rimId} x1="256" y1="0" x2="256" y2="512" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#ffffff" stopOpacity="0.30" />
          <stop offset="40%" stopColor="#94a3b8" stopOpacity="0.09" />
          <stop offset="100%" stopColor="#38bdf8" stopOpacity="0.26" />
        </linearGradient>
        <linearGradient id={leftId} x1="88" y1="78" x2="232" y2="370" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#ffffff" />
          <stop offset="52%" stopColor="#dce4ef" />
          <stop offset="100%" stopColor="#8b9cb3" />
        </linearGradient>
        <linearGradient id={rightId} x1="424" y1="78" x2="280" y2="370" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#bae6fd" />
          <stop offset="40%" stopColor="#38bdf8" />
          <stop offset="100%" stopColor="#1d4ed8" />
        </linearGradient>
        <linearGradient id={centerId} x1="256" y1="210" x2="256" y2="444" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#e0f2fe" />
          <stop offset="40%" stopColor="#38bdf8" />
          <stop offset="100%" stopColor="#1e40af" />
        </linearGradient>
        <clipPath id={clipId}>
          <rect width="512" height="512" rx="116" />
        </clipPath>
      </defs>
      <g clipPath={`url(#${clipId})`}>
        <rect width="512" height="512" fill={`url(#${bgId})`} />
        <rect width="512" height="512" fill={`url(#${glowId})`} />
      </g>
      <rect x="4" y="4" width="504" height="504" rx="112" stroke={`url(#${rimId})`} strokeWidth="10" />
      <path
        d="M 238 74 C 168 142 114 228 88 334 L 154 362 C 174 288 204 226 238 178 Z"
        fill={`url(#${leftId})`}
      />
      <path
        d="M 274 74 C 344 142 398 228 424 334 L 358 362 C 338 288 308 226 274 178 Z"
        fill={`url(#${rightId})`}
      />
      <path d="M 256 208 L 292 292 L 256 442 L 220 292 Z" fill={`url(#${centerId})`} />
      <path d="M 256 208 L 256 442 L 220 292 Z" fill="#ffffff" fillOpacity="0.28" />
    </svg>
  );
}
