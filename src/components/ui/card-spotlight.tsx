import React, { useState } from 'react';
import { motion, useMotionTemplate, useMotionValue } from 'motion/react';
import { cn } from '../../lib/utils';

interface CardSpotlightProps extends React.HTMLAttributes<HTMLDivElement> {
  radius?: number;
  darkMode?: boolean;
  children: React.ReactNode;
}

export function CardSpotlight({
  children,
  radius = 280,
  darkMode = false,
  className,
  ...props
}: CardSpotlightProps) {
  const mouseX = useMotionValue(0);
  const mouseY = useMotionValue(0);
  const [hovered, setHovered] = useState(false);

  function handleMouseMove(e: React.MouseEvent<HTMLDivElement>) {
    const { left, top } = e.currentTarget.getBoundingClientRect();
    mouseX.set(e.clientX - left);
    mouseY.set(e.clientY - top);
  }

  const spotColor = darkMode ? 'rgba(16, 185, 129, 0.14)' : 'rgba(16, 185, 129, 0.09)';
  const background = useMotionTemplate`radial-gradient(${radius}px circle at ${mouseX}px ${mouseY}px, ${spotColor}, transparent 80%)`;

  return (
    <div
      onMouseMove={handleMouseMove}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      className={cn(
        'relative overflow-hidden rounded-xl border transition-colors',
        darkMode
          ? 'bg-zinc-900/90 border-zinc-800 text-zinc-100'
          : 'bg-white border-zinc-200 text-zinc-900',
        className
      )}
      {...props}
    >
      <motion.div
        className="pointer-events-none absolute -inset-px rounded-xl transition-opacity duration-300"
        style={{
          opacity: hovered ? 1 : 0,
          background,
        }}
      />
      <div className="relative z-10">{children}</div>
    </div>
  );
}
