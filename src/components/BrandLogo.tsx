interface BrandLogoProps {
  size?: number;
  darkMode?: boolean;
  locked?: boolean;
  className?: string;
}

export function BrandLogo({
  size = 20,
  darkMode = false,
  locked = true,
  className = '',
}: BrandLogoProps) {
  const shackleStroke = darkMode ? '#E4E4E7' : '#1E293B';
  const cellFill = locked ? '#10B981' : '#0D9488';

  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 64 64"
      fill="none"
      aria-label="BLE brand logo"
      className={`shrink-0 ${className}`}
    >
      {/* Symmetric padlock shackle */}
      <path
        d="M20 29V21a12 12 0 0 1 24 0v8"
        stroke={shackleStroke}
        strokeWidth="6.5"
        strokeLinecap="round"
      />
      {/* Battery-cell padlock body */}
      <rect x="11" y="27" width="42" height="27" rx="6.5" fill={cellFill} />
      {/* Subtle battery terminal nub */}
      <rect x="52" y="36" width="4.5" height="9" rx="2" fill={cellFill} />
      {/* Crisp white horizontal charge bar */}
      <rect x="19" y="37.5" width="26" height="6" rx="3" fill="#FFFFFF" />
    </svg>
  );
}
