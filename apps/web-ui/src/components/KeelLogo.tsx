// Keel 品牌龙骨几何矢量 Logo 组件（使用 useId 隔离渐变 ID，支持 tile 底座与 mark 透明标两种形态）
import { useId } from 'react';

interface KeelLogoProps {
  /** tile: 带黑曜石玻璃圆角底座；mark: 仅透明几何龙骨 K 标识 */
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
  const spineId = `keel-spine-${uid}`;
  const upperId = `keel-upper-${uid}`;
  const lowerId = `keel-lower-${uid}`;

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
          <linearGradient id={spineId} x1="88" y1="54" x2="164" y2="458" gradientUnits="userSpaceOnUse">
            <stop offset="0%" stopColor="#ffffff" />
            <stop offset="58%" stopColor="#e2e8f0" />
            <stop offset="100%" stopColor="#a8b6c7" />
          </linearGradient>
          <linearGradient id={upperId} x1="428" y1="58" x2="196" y2="262" gradientUnits="userSpaceOnUse">
            <stop offset="0%" stopColor="#a7f3d0" />
            <stop offset="40%" stopColor="#34d399" />
            <stop offset="100%" stopColor="#10b981" />
          </linearGradient>
          <linearGradient id={lowerId} x1="278" y1="236" x2="432" y2="454" gradientUnits="userSpaceOnUse">
            <stop offset="0%" stopColor="#34d399" />
            <stop offset="50%" stopColor="#10b981" />
            <stop offset="100%" stopColor="#047857" />
          </linearGradient>
        </defs>
        <path d="M 88 82 L 160 56 L 160 434 L 88 458 Z" fill={`url(#${spineId})`} />
        <path d="M 196 220 L 358 58 L 420 58 L 420 96 L 256 260 L 196 260 Z" fill={`url(#${upperId})`} />
        <path d="M 264 292 L 318 238 L 426 454 L 344 454 Z" fill={`url(#${lowerId})`} />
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
          <stop offset="0%" stopColor="#1d2432" />
          <stop offset="50%" stopColor="#11151d" />
          <stop offset="100%" stopColor="#080a0f" />
        </linearGradient>
        <radialGradient
          id={glowId}
          cx="0"
          cy="0"
          r="1"
          gradientUnits="userSpaceOnUse"
          gradientTransform="translate(278 256) rotate(30) scale(230 210)"
        >
          <stop offset="0%" stopColor="#10b981" stopOpacity="0.34" />
          <stop offset="55%" stopColor="#059669" stopOpacity="0.12" />
          <stop offset="100%" stopColor="#059669" stopOpacity="0" />
        </radialGradient>
        <linearGradient id={rimId} x1="256" y1="0" x2="256" y2="512" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#ffffff" stopOpacity="0.28" />
          <stop offset="40%" stopColor="#ffffff" stopOpacity="0.08" />
          <stop offset="100%" stopColor="#34d399" stopOpacity="0.22" />
        </linearGradient>
        <linearGradient id={spineId} x1="120" y1="90" x2="180" y2="424" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#ffffff" />
          <stop offset="55%" stopColor="#e2e8f0" />
          <stop offset="100%" stopColor="#9fb0c2" />
        </linearGradient>
        <linearGradient id={upperId} x1="396" y1="92" x2="208" y2="262" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#a7f3d0" />
          <stop offset="40%" stopColor="#34d399" />
          <stop offset="100%" stopColor="#10b981" />
        </linearGradient>
        <linearGradient id={lowerId} x1="274" y1="242" x2="400" y2="420" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#34d399" />
          <stop offset="50%" stopColor="#10b981" />
          <stop offset="100%" stopColor="#047857" />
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
      <path d="M 116 112 L 176 90 L 176 402 L 116 422 Z" fill={`url(#${spineId})`} />
      <path d="M 206 226 L 340 92 L 392 92 L 392 124 L 256 260 L 206 260 Z" fill={`url(#${upperId})`} />
      <path d="M 264 286 L 308 242 L 396 418 L 328 418 Z" fill={`url(#${lowerId})`} />
    </svg>
  );
}
