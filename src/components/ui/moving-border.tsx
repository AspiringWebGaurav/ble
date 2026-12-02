import React, { useRef } from 'react';
import {
  motion,
  useAnimationFrame,
  useMotionTemplate,
  useMotionValue,
  useTransform,
} from 'motion/react';
import { cn } from '../../lib/utils';

interface MovingBorderCardProps {
  active?: boolean;
  darkMode?: boolean;
  borderRadius?: string;
  duration?: number;
  className?: string;
  containerClassName?: string;
  children: React.ReactNode;
}

export function MovingBorderCard({
  active = false,
  darkMode = false,
  borderRadius = '0.75rem',
  duration = 3200,
  className,
  containerClassName,
  children,
}: MovingBorderCardProps) {
  return (
    <div
      className={cn(
        'relative overflow-hidden p-[1px] transition-colors',
        !active &&
          (darkMode ? 'bg-zinc-800' : 'bg-zinc-200'),
        containerClassName
      )}
      style={{ borderRadius }}
    >
      {active && (
        <div
          className="absolute inset-0 pointer-events-none"
          style={{ borderRadius: `calc(${borderRadius} * 0.96)` }}
        >
          <MovingBeam duration={duration} rx="18" ry="18" />
        </div>
      )}

      <div
        className={cn(
          'relative h-full w-full antialiased',
          darkMode ? 'bg-zinc-900/95 text-zinc-100' : 'bg-white text-zinc-900',
          className
        )}
        style={{ borderRadius: `calc(${borderRadius} * 0.94)` }}
      >
        {children}
      </div>
    </div>
  );
}

function MovingBeam({
  duration = 3200,
  rx = '18',
  ry = '18',
}: {
  duration?: number;
  rx?: string;
  ry?: string;
}) {
  const pathRef = useRef<SVGRectElement | null>(null);
  const progress = useMotionValue<number>(0);

  useAnimationFrame((time) => {
    const length = pathRef.current?.getTotalLength();
    if (length) {
      const pxPerMs = length / duration;
      progress.set((time * pxPerMs) % length);
    }
  });

  const x = useTransform(progress, (val) => pathRef.current?.getPointAtLength(val).x ?? 0);
  const y = useTransform(progress, (val) => pathRef.current?.getPointAtLength(val).y ?? 0);
  const transform = useMotionTemplate`translateX(${x}px) translateY(${y}px) translateX(-50%) translateY(-50%)`;

  return (
    <>
      <svg
        xmlns="http://www.w3.org/2000/svg"
        preserveAspectRatio="none"
        className="absolute h-full w-full"
        width="100%"
        height="100%"
      >
        <rect
          fill="none"
          width="100%"
          height="100%"
          rx={rx}
          ry={ry}
          ref={pathRef}
        />
      </svg>
      <motion.div
        style={{
          position: 'absolute',
          top: 0,
          left: 0,
          display: 'inline-block',
          transform,
        }}
      >
        <div className="h-24 w-24 bg-[radial-gradient(#10b981_40%,transparent_68%)] opacity-85" />
      </motion.div>
    </>
  );
}
