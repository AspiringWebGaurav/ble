import { cn } from '../../lib/utils';

export function AmbientGrid({ darkMode }: { darkMode: boolean }) {
  return (
    <div
      className={cn(
        'pointer-events-none fixed inset-0 z-0',
        darkMode ? 'bg-dot-pattern-dark' : 'bg-dot-pattern-light'
      )}
    >
      <div
        className={cn(
          'absolute inset-0',
          darkMode
            ? 'bg-[radial-gradient(ellipse_at_top,rgba(16,185,129,0.08),transparent_60%)]'
            : 'bg-[radial-gradient(ellipse_at_top,rgba(16,185,129,0.06),transparent_60%)]'
        )}
      />
    </div>
  );
}
