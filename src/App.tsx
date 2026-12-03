import { useEffect, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import {
  ArrowLeft,
  BatteryCharging,
  Check,
  Copy,
  Lock,
  LockOpen,
  Moon,
  PlugZap,
  RefreshCw,
  ShieldAlert,
  SlidersHorizontal,
  Sun,
} from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import * as api from './api';
import { BrandLogo } from './components/BrandLogo';
import { CardSpotlight } from './components/ui/card-spotlight';
import { cn } from './lib/utils';
import type {
  AppBootstrap,
  AppSettings,
  BatterySnapshot,
  HardwareBanStatus,
  UpdateStatus,
} from './types';

export default function App() {
  const [boot, setBoot] = useState<AppBootstrap | null>(null);
  const [battery, setBattery] = useState<BatterySnapshot | null>(null);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [banStatus, setBanStatus] = useState<HardwareBanStatus | null>(null);
  const [updateStatus, setUpdateStatus] = useState<UpdateStatus | null>(null);

  const [inSettings, setInSettings] = useState(false);
  const [settingsTab, setSettingsTab] = useState<'controls' | 'terms' | 'privacy' | 'aou'>('controls');
  const [showAlertDetail, setShowAlertDetail] = useState(false);
  const [toggling, setToggling] = useState(false);
  const [refreshingHw, setRefreshingHw] = useState(false);
  const [confirmReset, setConfirmReset] = useState(false);
  const [customPctInput, setCustomPctInput] = useState('');
  const [actionError, setActionError] = useState<string | null>(null);
  const [copiedHwid, setCopiedHwid] = useState(false);

  const darkMode = settings?.dark_mode ?? false;

  useEffect(() => {
    document.documentElement.classList.toggle('dark', darkMode);
    document.documentElement.style.colorScheme = darkMode ? 'dark' : 'light';
    document.documentElement.style.backgroundColor = darkMode ? '#09090b' : '#ffffff';
  }, [darkMode]);

  useEffect(() => {
    let mounted = true;
    void api.setFlyoutExpanded(false);

    api
      .getBootstrap()
      .then((data) => {
        if (!mounted) return;
        setBoot(data);
        setBattery(data.battery);
        setSettings(data.settings);
        setBanStatus(data.ban_status);
        setUpdateStatus(data.update_status);
      })
      .catch((err) => {
        if (mounted) setActionError(String(err));
      });

    if (!api.isTauriRuntime()) return;

    const triggerUiUpdateCheck = async () => {
      if (typeof document !== 'undefined' && document.visibilityState !== 'visible') {
        return;
      }
      if (api.isTauriRuntime()) {
        const winVisible = await getCurrentWindow()
          .isVisible()
          .catch(() => false);
        if (!winVisible) return;
      }
      void api.checkUpdatesNow(false).catch(() => {});
    };

    const unlistenBattery = listen<BatterySnapshot>('battery-updated', (e) => {
      setBattery(e.payload);
    });
    const unlistenOta = listen<UpdateStatus>('ota-status', (e) => {
      setUpdateStatus(e.payload);
    });
    const unlistenUiOpened = listen('ui-opened', () => {
      triggerUiUpdateCheck();
    });
    const unlistenBan = listen<HardwareBanStatus>('hwid-ban-updated', (e) => {
      setBanStatus(e.payload);
    });
    const unlistenReset = listen('flyout-reset', () => {
      setInSettings(false);
      setSettingsTab('controls');
      setShowAlertDetail(false);
      setConfirmReset(false);
      setCustomPctInput('');
    });

    triggerUiUpdateCheck();

    let lastActivitySent = 0;
    const onAppActivity = () => {
      const now = Date.now();
      if (now - lastActivitySent >= 250) {
        lastActivitySent = now;
        api.recordAppActivity();
      }
    };
    window.addEventListener('pointerdown', onAppActivity, { passive: true });
    window.addEventListener('keydown', onAppActivity, { passive: true });

    const onOnline = () => {
      triggerUiUpdateCheck();
    };
    const onVisibilityChange = () => {
      if (document.visibilityState === 'visible') {
        triggerUiUpdateCheck();
      }
    };
    window.addEventListener('online', onOnline);
    document.addEventListener('visibilitychange', onVisibilityChange);

    // Lock reload/hard-refresh shortcuts & context menu in production only (enabled in dev)
    const blockProdReload = (e: KeyboardEvent) => {
      if (import.meta.env.DEV) return;
      const key = e.key.toLowerCase();
      if (key === 'f5' || ((e.ctrlKey || e.metaKey) && key === 'r')) {
        e.preventDefault();
      }
    };
    const blockProdContextMenu = (e: MouseEvent) => {
      if (!import.meta.env.DEV) e.preventDefault();
    };
    window.addEventListener('keydown', blockProdReload);
    window.addEventListener('contextmenu', blockProdContextMenu);

    return () => {
      mounted = false;
      window.removeEventListener('pointerdown', onAppActivity);
      window.removeEventListener('keydown', onAppActivity);
      window.removeEventListener('online', onOnline);
      document.removeEventListener('visibilitychange', onVisibilityChange);
      window.removeEventListener('keydown', blockProdReload);
      window.removeEventListener('contextmenu', blockProdContextMenu);
      void unlistenBattery.then((fn) => fn());
      void unlistenOta.then((fn) => fn());
      void unlistenUiOpened.then((fn) => fn());
      void unlistenBan.then((fn) => fn());
      void unlistenReset.then((fn) => fn());
    };
  }, []);

  if (!boot || !battery || !settings || !banStatus) {
    return (
      <div className="h-full w-full flex items-center justify-center bg-white dark:bg-zinc-950 text-zinc-400 text-[11px] font-mono-tabular">
        BLE...
      </div>
    );
  }

  async function handleToggleLock() {
    if (toggling || !battery?.lock_supported) return;
    setActionError(null);
    setToggling(true);
    try {
      const nextEnabled = !(battery.lock_enabled ?? false);
      const updated = await api.setChargeLock(nextEnabled);
      setBattery(updated);
      setSettings((s) => (s ? { ...s, desired_lock_enabled: nextEnabled } : s));
    } catch (err) {
      setActionError(typeof err === 'string' ? err : String(err));
    } finally {
      setToggling(false);
    }
  }

  async function handleSaveSettings(next: AppSettings) {
    setSettings(next);
    try {
      const saved = await api.updateSettings(next);
      setSettings(saved);
    } catch (err) {
      setActionError(String(err));
    }
  }

  async function handleCopyHwid() {
    if (!boot) return;
    try {
      await navigator.clipboard.writeText(boot.hwid.hwid);
      setCopiedHwid(true);
      window.setTimeout(() => setCopiedHwid(false), 1600);
    } catch {}
  }

  function handleSetSettingsOpen(open: boolean) {
    setInSettings(open);
    if (!open) setSettingsTab('controls');
    void api.setFlyoutExpanded(open);
  }

  async function handleRefreshHardware() {
    if (refreshingHw) return;
    setRefreshingHw(true);
    try {
      const updated = await api.refreshHardwareBackend();
      setBattery(updated);
    } catch (err) {
      setActionError(String(err));
    } finally {
      setRefreshingHw(false);
    }
  }

  if (banStatus.is_banned) {
    return (
      <div
        className={cn(
          'h-full w-full p-3 flex flex-col justify-center border',
          darkMode
            ? 'bg-zinc-950 border-rose-900/60 text-zinc-100'
            : 'bg-white border-rose-200 text-zinc-900'
        )}
      >
        <div className="flex items-center gap-2 text-rose-500 mb-1.5">
          <ShieldAlert className="w-4 h-4 shrink-0" />
          <span className="text-xs font-bold">Hardware Access Revoked</span>
        </div>
        <p className="text-[11px] text-zinc-500 dark:text-zinc-400 leading-snug mb-2">
          {banStatus.reason || 'Hardware ID permanently banned.'}
        </p>
        <div className="font-mono-tabular text-[10px] text-zinc-400">{boot.hwid.hwid}</div>
      </div>
    );
  }

  const lockActive = battery.lock_enabled === true;
  const otaStage = (() => {
    if (!updateStatus) return null;
    switch (updateStatus.state) {
      case 'available':
        return {
          label: updateStatus.latest_version ? `NEW v${updateStatus.latest_version}` : 'UPDATE',
          pill: 'bg-emerald-500/15 text-emerald-600 dark:text-emerald-400 animate-pulse',
          text: 'text-emerald-500 font-semibold',
          dot: 'bg-emerald-500 animate-pulse',
        };
      case 'downloading':
        return {
          label: `DOWNLOADING ${Math.max(1, Math.round(updateStatus.progress_pct ?? 1))}%`,
          pill: 'bg-emerald-500/15 text-emerald-600 dark:text-emerald-400',
          text: 'text-emerald-500 font-semibold',
          dot: 'bg-emerald-500 animate-pulse',
        };
      case 'verifying':
        return {
          label: 'VERIFYING',
          pill: 'bg-indigo-500/15 text-indigo-600 dark:text-indigo-400 animate-pulse',
          text: 'text-indigo-500 font-semibold',
          dot: 'bg-indigo-500 animate-pulse',
        };
      case 'queued':
        return {
          label: 'QUEUED',
          pill: 'bg-amber-500/15 text-amber-600 dark:text-amber-400',
          text: 'text-amber-500 font-semibold',
          dot: 'bg-amber-500 animate-pulse',
        };
      case 'patching':
        return {
          label: 'PATCHING',
          pill: 'bg-violet-500/15 text-violet-600 dark:text-violet-400 animate-pulse',
          text: 'text-violet-500 font-semibold',
          dot: 'bg-violet-500 animate-pulse',
        };
      case 'installing':
        return {
          label: 'WORKING',
          pill: 'bg-sky-500/15 text-sky-600 dark:text-sky-400 animate-pulse',
          text: 'text-sky-500 font-semibold',
          dot: 'bg-sky-500 animate-pulse',
        };
      case 'restarting':
        return {
          label: 'RESTARTING',
          pill: 'bg-purple-500/15 text-purple-600 dark:text-purple-400 animate-pulse',
          text: 'text-purple-500 font-semibold',
          dot: 'bg-purple-500 animate-pulse',
        };
      default:
        return null;
    }
  })();

  return (
    <div
      className={cn(
        'h-full w-full flex flex-col justify-between border overflow-hidden select-none',
        darkMode
          ? 'bg-zinc-950 border-zinc-800 text-zinc-100'
          : 'bg-white border-zinc-200 text-zinc-900'
      )}
    >
      {/* Ultra-slim draggable header */}
      <div
        data-tauri-drag-region
        className={cn(
          'relative px-3 py-2 flex items-center justify-between gap-2 border-b',
          darkMode ? 'border-zinc-800/80' : 'border-zinc-100'
        )}
      >
        <div data-tauri-drag-region className="flex items-center gap-2 h-6 min-w-0">
          {inSettings ? (
            <button
              type="button"
              onClick={() => {
                if (settingsTab !== 'controls') {
                  setSettingsTab('controls');
                } else {
                  handleSetSettingsOpen(false);
                }
              }}
              className={cn(
                'h-6 px-2 rounded-md inline-flex items-center gap-1 text-[11px] font-semibold leading-none cursor-pointer transition-colors shrink-0',
                darkMode
                  ? 'bg-zinc-900 hover:bg-zinc-800 text-zinc-200'
                  : 'bg-zinc-100 hover:bg-zinc-200 text-zinc-800'
              )}
              title={settingsTab !== 'controls' ? 'Back to Settings' : 'Back to Battery & Lock'}
            >
              <ArrowLeft className="w-3 h-3 shrink-0" />
              <span className="leading-none">Back</span>
            </button>
          ) : (
            <BrandLogo size={16} darkMode={darkMode} locked={lockActive} />
          )}
          <span
            data-tauri-drag-region
            className="inline-flex items-center gap-1.5 h-6 min-w-0 text-[11px] leading-none tabular-nums"
          >
            <span data-tauri-drag-region className="font-bold tracking-tight leading-none shrink-0">
              {inSettings ? 'Settings' : 'BLE'}
            </span>
            <span className="font-medium leading-none text-zinc-400 shrink-0">
              v{boot.version}
            </span>
            {otaStage && !inSettings && (
              <span
                className={cn(
                  'ml-0.5 px-1.5 py-0.5 rounded text-[9px] font-semibold leading-none truncate max-w-[120px]',
                  otaStage.pill
                )}
                title={
                  updateStatus?.latest_version
                    ? `Update v${updateStatus.latest_version}: ${otaStage.label}`
                    : otaStage.label
                }
              >
                {otaStage.label}
              </span>
            )}
          </span>
        </div>

        {/* Hairline GPU-composited OTA download track (Downex-style) */}
        {updateStatus?.state === 'downloading' && (
          <div
            aria-hidden="true"
            className={cn(
              'absolute inset-x-0 bottom-0 h-[2px] overflow-hidden pointer-events-none',
              darkMode ? 'bg-zinc-800/80' : 'bg-zinc-200/80'
            )}
          >
            <div
              className={cn(
                'h-full w-full origin-left transition-transform duration-150 bg-gradient-to-r',
                darkMode
                  ? 'from-emerald-500 via-emerald-400 to-teal-300'
                  : 'from-emerald-600 via-emerald-500 to-teal-400'
              )}
              style={{
                transform: `scaleX(${Math.min(100, Math.max(0, updateStatus.progress_pct ?? 0)) / 100})`,
              }}
            />
          </div>
        )}

        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => void handleSaveSettings({ ...settings, dark_mode: !darkMode })}
            className={cn(
              'p-1 rounded-md cursor-pointer transition-colors',
              darkMode ? 'hover:bg-zinc-800 text-zinc-400' : 'hover:bg-zinc-100 text-zinc-500'
            )}
            title="Toggle theme"
          >
            {darkMode ? <Sun className="w-3.5 h-3.5" /> : <Moon className="w-3.5 h-3.5" />}
          </button>
          <button
            type="button"
            onClick={() => handleSetSettingsOpen(!inSettings)}
            className={cn(
              'p-1 rounded-md cursor-pointer transition-colors',
              inSettings
                ? darkMode
                  ? 'bg-zinc-800 text-white'
                  : 'bg-zinc-900 text-white'
                : darkMode
                  ? 'hover:bg-zinc-800 text-zinc-400'
                  : 'hover:bg-zinc-100 text-zinc-500'
            )}
            title="Settings & HWID"
          >
            <SlidersHorizontal className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>

      {/* Main Content — GPU-composited AnimatePresence synchronized with DWM VSync resize */}
      <AnimatePresence mode="wait" initial={false}>
        {!inSettings ? (
          <motion.div
            key="landing-view"
            initial={{ opacity: 0, scale: 0.97 }}
            animate={{ opacity: 1, scale: 1 }}
            exit={{ opacity: 0, scale: 0.97 }}
            transition={{ duration: 0.11, ease: [0.22, 1, 0.36, 1] }}
            className="gpu-layer flex-1 px-3 py-2.5 flex items-center justify-between gap-3"
          >
          {/* Left: Battery % + subtle malfunction dot if anomaly detected */}
          <CardSpotlight
            darkMode={darkMode}
            radius={140}
            className="flex-1 h-full px-3.5 py-2.5 flex flex-col justify-center relative"
          >
            {battery.health_alert && (
              <button
                type="button"
                onClick={() => setShowAlertDetail((v) => !v)}
                title={battery.health_alert}
                className="absolute top-2.5 right-2.5 p-1 rounded-full cursor-pointer hover:bg-zinc-100 dark:hover:bg-zinc-800"
              >
                <span
                  className={cn(
                    'block w-2 h-2 rounded-full',
                    battery.health_severity === 'critical' ? 'bg-rose-500 animate-pulse' : 'bg-amber-500'
                  )}
                />
              </button>
            )}

            <div className="flex items-baseline gap-0.5">
              <span className="font-mono-tabular text-[40px] font-bold leading-none tracking-tight">
                {battery.battery_present ? battery.level_percent : '--'}
              </span>
              <span className="font-mono-tabular text-lg font-semibold text-zinc-400">%</span>
            </div>
            <div className="mt-1.5 flex items-center gap-1 text-[10px] font-medium text-zinc-500 dark:text-zinc-400">
              {battery.is_charging ? (
                <BatteryCharging className="w-3 h-3 text-emerald-500" />
              ) : (
                <PlugZap className="w-3 h-3 text-zinc-400" />
              )}
              <span>
                {!battery.battery_present
                  ? 'AC Power'
                  : battery.is_charging
                    ? 'Charging'
                    : battery.ac_plugged
                      ? 'Plugged In'
                      : 'On Battery'}
              </span>
            </div>
            {showAlertDetail && battery.health_alert && (
              <div className="mt-1 text-[9px] text-amber-500 dark:text-amber-400 leading-tight line-clamp-2">
                {battery.health_alert}
              </div>
            )}
            {!showAlertDetail && actionError && (
              <div className="mt-1 text-[9px] text-rose-500 truncate">{actionError}</div>
            )}
          </CardSpotlight>

          {/* Right: Honest Lifecycle Phase Lock / Retry / Error Button */}
          {(() => {
            const phase = battery.connection_phase;
            const isConn = phase === 'connected';
            const isDisconnected = phase === 'disconnected';
            const isError = phase === 'error';
            const isUnsupported = phase === 'unsupported';
            const canClick = (isConn && battery.lock_supported && !toggling) || ((isDisconnected || isError) && !refreshingHw);

            const target = settings.target_lock_percent;
            const level = battery.level_percent;
            const dynamicLockSub =
              !battery.battery_present
                ? `At ${target}%`
                : level > target
                  ? `Will lock at ${target}%`
                  : level < target
                    ? battery.is_charging
                      ? `Charging to ${target}%`
                      : `Cap at ${target}%`
                    : `At ${target}%`;

            const label = toggling
              ? 'Applying...'
              : refreshingHw
                ? 'Checking...'
                : isError
                  ? 'Error'
                  : isDisconnected
                    ? 'Disconnected'
                    : isUnsupported
                      ? 'Unavailable'
                      : lockActive
                        ? 'Locked'
                        : 'Lock';

            const subLabel =
              !toggling && !refreshingHw && isConn && lockActive ? dynamicLockSub : null;

            const tooltip =
              battery.connection_error ||
              (isUnsupported
                ? battery.lock_note
                : isDisconnected
                  ? 'Driver disconnected — click to reconnect'
                  : lockActive
                    ? !battery.battery_present
                      ? `Locked (${target}% target) — Click to unlock`
                      : level > target
                        ? `Charge paused above ${target}% — will lock at ${target}% once battery drops (currently ${level}%). Click to unlock.`
                        : level < target
                          ? `Charging capped at ${target}% (currently ${level}%). Click to unlock.`
                          : `Locked at ${target}% — holding charge steady. Click to unlock.`
                    : `Unlocked — Click to lock (${target}% target)`);

            return (
              <button
                type="button"
                disabled={!canClick}
                onClick={() => {
                  if (isDisconnected || isError) {
                    void handleRefreshHardware();
                  } else if (isConn) {
                    void handleToggleLock();
                  }
                }}
                title={tooltip}
                className={cn(
                  'gpu-layer w-[102px] h-full rounded-xl border flex flex-col items-center justify-center gap-1.5 transition-all active:scale-[0.97] shrink-0',
                  !canClick && 'opacity-50 cursor-not-allowed',
                  canClick && 'cursor-pointer',
                  isError
                    ? 'bg-rose-500/12 border-rose-500/45 text-rose-500 hover:bg-rose-500/20'
                    : isDisconnected
                      ? 'bg-amber-500/12 border-amber-500/45 text-amber-500 hover:bg-amber-500/20'
                      : isConn && lockActive
                        ? 'bg-emerald-500/15 border-emerald-500/50 text-emerald-500 hover:bg-emerald-500/20'
                        : darkMode
                          ? 'bg-zinc-900 border-zinc-800 text-zinc-300 hover:bg-zinc-800'
                          : 'bg-zinc-50 border-zinc-200 text-zinc-700 hover:bg-zinc-100'
                )}
              >
                <div
                  className={cn(
                    'w-10 h-10 rounded-full flex items-center justify-center transition-colors',
                    isError
                      ? 'bg-rose-500 text-white'
                      : isDisconnected
                        ? 'bg-amber-500 text-white'
                        : isConn && lockActive
                          ? 'bg-emerald-500 text-white shadow-sm shadow-emerald-500/30'
                          : darkMode
                            ? 'bg-zinc-800 text-zinc-300'
                            : 'bg-zinc-200 text-zinc-700'
                  )}
                >
                  {isError || isDisconnected ? (
                    <RefreshCw className={cn('w-4 h-4', refreshingHw && 'animate-spin')} />
                  ) : isConn && lockActive ? (
                    <Lock className="w-4 h-4" />
                  ) : (
                    <LockOpen className="w-4 h-4" />
                  )}
                </div>
                <div className="flex flex-col items-center px-1.5 text-center">
                  <span className="font-mono-tabular text-[10px] font-semibold tracking-tight leading-tight">
                    {label}
                  </span>
                  {subLabel && (
                    <span className="font-mono-tabular text-[8.5px] font-medium tracking-tight opacity-85 leading-tight mt-0.5">
                      {subLabel}
                    </span>
                  )}
                </div>
              </button>
            );
          })()}
          </motion.div>
        ) : (
          <motion.div
            key="settings-bubble"
            initial={{ opacity: 0, scale: 0.97, y: 4 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 4 }}
            transition={{ duration: 0.14, ease: [0.22, 1, 0.36, 1] }}
            className="gpu-layer flex-1 flex flex-col justify-between text-[11px] overflow-hidden"
          >
          {/* Settings Body */}
          {settingsTab === 'controls' && (
            <div className="flex-1 px-3.5 py-2.5 flex flex-col justify-between gap-2 overflow-y-auto">
              {/* Group 1: Charge & Behavior Controls */}
              <div
                className={cn(
                  'rounded-xl border divide-y',
                  darkMode
                    ? 'bg-zinc-900/50 border-zinc-800 divide-zinc-800'
                    : 'bg-zinc-50/60 border-zinc-200/90 divide-zinc-200/80'
                )}
              >
                <div
                  className="px-3 py-2 flex items-center justify-between gap-2"
                  title="Choose when BLE should stop charging your battery (60% is best for battery life)"
                >
                  <span className="text-zinc-600 dark:text-zinc-300 font-medium shrink-0">
                    Stop charging at
                  </span>
                  <div className="flex items-center gap-1">
                    {[60, 75, 80].map((val) => (
                      <button
                        key={val}
                        type="button"
                        onClick={() => {
                          setCustomPctInput('');
                          void handleSaveSettings({
                            ...settings,
                            target_lock_percent: val,
                          });
                        }}
                        className={cn(
                          'px-1.5 py-0.5 rounded font-mono-tabular text-[10px] border cursor-pointer transition-colors',
                          settings.target_lock_percent === val
                            ? 'bg-emerald-600 border-emerald-600 text-white'
                            : darkMode
                              ? 'bg-zinc-900 border-zinc-700 text-zinc-300 hover:border-zinc-500'
                              : 'bg-white border-zinc-200 text-zinc-700 hover:border-zinc-300'
                        )}
                      >
                        {val}%
                      </button>
                    ))}
                    {(() => {
                      const parsedCustom = Number.parseInt(customPctInput.trim(), 10);
                      const isCustomValid =
                        /^\d+$/.test(customPctInput.trim()) &&
                        parsedCustom >= 1 &&
                        parsedCustom <= 90;
                      const canApplyCustom =
                        isCustomValid &&
                        (parsedCustom !== settings.target_lock_percent ||
                          !settings.desired_lock_enabled);
                      const canResetTarget =
                        settings.target_lock_percent !== 60 || customPctInput.trim() !== '';

                      return (
                        <>
                          <form
                            onSubmit={(e) => {
                              e.preventDefault();
                              if (!canApplyCustom) return;
                              setCustomPctInput('');
                              void handleSaveSettings({
                                ...settings,
                                target_lock_percent: parsedCustom,
                                desired_lock_enabled: true,
                              });
                            }}
                            className="inline-flex items-center"
                          >
                            <input
                              type="number"
                              min={1}
                              max={90}
                              placeholder="1-90"
                              value={customPctInput}
                              onChange={(e) => setCustomPctInput(e.target.value)}
                              title="Custom lock percentage (1-90%)"
                              className={cn(
                                'w-9 px-1 py-0.5 rounded-l font-mono-tabular text-[10px] border outline-none text-center',
                                !isCustomValid && customPctInput.trim() !== ''
                                  ? 'border-rose-500 text-rose-500'
                                  : ![60, 75, 80].includes(settings.target_lock_percent)
                                    ? 'border-emerald-600'
                                    : darkMode
                                      ? 'bg-zinc-900 border-zinc-700 text-zinc-100 focus:border-emerald-500'
                                      : 'bg-white border-zinc-300 text-zinc-900 focus:border-emerald-500'
                              )}
                            />
                            <span
                              className={cn(
                                'px-1 py-0.5 border-y font-mono-tabular text-[10px]',
                                darkMode
                                  ? 'bg-zinc-800 border-zinc-700 text-zinc-400'
                                  : 'bg-zinc-100 border-zinc-300 text-zinc-500'
                              )}
                            >
                              %
                            </span>
                            <button
                              type="submit"
                              disabled={!canApplyCustom}
                              className={cn(
                                'px-2 py-0.5 rounded-r font-mono-tabular text-[10px] font-semibold border transition-colors',
                                canApplyCustom
                                  ? 'bg-emerald-600 hover:bg-emerald-500 text-white border-emerald-600 cursor-pointer'
                                  : darkMode
                                    ? 'bg-zinc-900 border-zinc-800 text-zinc-600 cursor-not-allowed'
                                    : 'bg-zinc-100 border-zinc-200 text-zinc-400 cursor-not-allowed'
                              )}
                              title={
                                !isCustomValid
                                  ? 'Enter a number between 1 and 90'
                                  : canApplyCustom
                                    ? `Apply & Lock at ${parsedCustom}%`
                                    : 'Already locked at this level'
                              }
                            >
                              Lock
                            </button>
                          </form>
                          <button
                            type="button"
                            disabled={!canResetTarget}
                            onClick={() => {
                              setCustomPctInput('');
                              void handleSaveSettings({
                                ...settings,
                                target_lock_percent: 60,
                              });
                            }}
                            className={cn(
                              'px-1.5 py-0.5 rounded font-mono-tabular text-[10px] border transition-colors',
                              canResetTarget
                                ? darkMode
                                  ? 'bg-zinc-900 border-zinc-700 text-zinc-300 hover:text-white cursor-pointer'
                                  : 'bg-white border-zinc-300 text-zinc-700 hover:text-zinc-900 cursor-pointer'
                                : darkMode
                                  ? 'bg-zinc-900/50 border-zinc-800 text-zinc-600 cursor-not-allowed'
                                  : 'bg-zinc-50 border-zinc-200 text-zinc-400 cursor-not-allowed'
                            )}
                            title={
                              canResetTarget
                                ? 'Reset back to default 60%'
                                : 'Already at default 60%'
                            }
                          >
                            Reset
                          </button>
                        </>
                      );
                    })()}
                  </div>
                </div>

                <div
                  className="px-3 py-2 flex items-center justify-between"
                  title="Automatically turns battery lock back on when your laptop wakes from sleep"
                >
                  <span className="text-zinc-600 dark:text-zinc-300 font-medium">
                    Keep locked after sleep
                  </span>
                  <button
                    type="button"
                    onClick={() =>
                      void handleSaveSettings({
                        ...settings,
                        enforce_lock_on_wake: !settings.enforce_lock_on_wake,
                      })
                    }
                    className={cn(
                      'w-10 py-0.5 rounded font-mono-tabular font-semibold cursor-pointer border text-[10px] text-center transition-colors',
                      settings.enforce_lock_on_wake
                        ? 'bg-emerald-600 border-emerald-600 text-white'
                        : darkMode
                          ? 'bg-zinc-900 border-zinc-700 text-zinc-300'
                          : 'bg-white border-zinc-300 text-zinc-600'
                    )}
                  >
                    {settings.enforce_lock_on_wake ? 'ON' : 'OFF'}
                  </button>
                </div>

                <div
                  className="px-3 py-2 flex items-center justify-between"
                  title="Keep BLE running quietly in the system tray when you close the popup"
                >
                  <span className="text-zinc-600 dark:text-zinc-300 font-medium">
                    Keep in tray on close
                  </span>
                  <button
                    type="button"
                    onClick={() =>
                      void handleSaveSettings({
                        ...settings,
                        minimize_to_tray: !settings.minimize_to_tray,
                      })
                    }
                    className={cn(
                      'w-10 py-0.5 rounded font-mono-tabular font-semibold cursor-pointer border text-[10px] text-center transition-colors',
                      settings.minimize_to_tray
                        ? 'bg-emerald-600 border-emerald-600 text-white'
                        : darkMode
                          ? 'bg-zinc-900 border-zinc-700 text-zinc-300'
                          : 'bg-white border-zinc-300 text-zinc-600'
                    )}
                  >
                    {settings.minimize_to_tray ? 'ON' : 'OFF'}
                  </button>
                </div>
              </div>

              {/* Group 2: Symmetric 3x2 Live Battery Info */}
              <div
                className={cn(
                  'rounded-xl border px-3 py-2 font-mono-tabular text-[10px]',
                  darkMode ? 'bg-zinc-900/50 border-zinc-800' : 'bg-zinc-50/60 border-zinc-200/90'
                )}
              >
                <div className="grid grid-cols-3 gap-x-3 gap-y-2">
                  <div title="How much charge your battery holds compared to when it was new">
                    <div className="text-[9px] text-zinc-400 font-sans">Battery Health</div>
                    <div className="font-semibold">
                      {battery.health_percent !== null ? `${battery.health_percent}%` : '--'}
                    </div>
                  </div>
                  <div title="Electricity going in (+) or out (-) of the battery right now. 0W (Bypass) means your laptop is running on AC while battery charging is paused.">
                    <div className="text-[9px] text-zinc-400 font-sans">Power Flow</div>
                    <div className="font-semibold">
                      {battery.rate_mw !== null
                        ? Math.abs(battery.rate_mw) < 50
                          ? battery.ac_plugged
                            ? '0W · Bypass'
                            : '0.0W'
                          : `${battery.is_charging ? '+' : '-'}${(Math.abs(battery.rate_mw) / 1000).toFixed(1)}W`
                        : battery.ac_plugged
                          ? 'AC Bypass'
                          : '--'}
                    </div>
                  </div>
                  <div title="Current battery voltage">
                    <div className="text-[9px] text-zinc-400 font-sans">Voltage</div>
                    <div className="font-semibold">
                      {battery.voltage_mv !== null
                        ? `${(battery.voltage_mv / 1000).toFixed(2)}V`
                        : '--'}
                    </div>
                  </div>
                  <div title="Total full charge cycles completed since new">
                    <div className="text-[9px] text-zinc-400 font-sans">Charge Count</div>
                    <div className="font-semibold">
                      {battery.cycle_count !== null ? battery.cycle_count : '--'}
                    </div>
                  </div>
                  <div title="Windows Battery Saver mode status">
                    <div className="text-[9px] text-zinc-400 font-sans">Power Saver</div>
                    <div className="font-semibold">
                      {battery.battery_saver ? 'ON' : 'OFF'}
                    </div>
                  </div>
                  <div title="Watches for sudden drops or faults and pauses auto-lock if needed">
                    <div className="text-[9px] text-zinc-400 font-sans">Safety Check</div>
                    <div
                      className={cn(
                        'font-semibold',
                        battery.health_severity === 'critical'
                          ? 'text-rose-500'
                          : battery.health_severity === 'warn'
                            ? 'text-amber-500'
                            : 'text-emerald-500'
                      )}
                    >
                      {battery.health_severity === 'ok'
                        ? 'Good'
                        : battery.health_severity === 'warn'
                          ? 'Warning'
                          : 'Paused'}
                    </div>
                  </div>
                </div>
              </div>

              {/* Group 3: Laptop, Device ID & Actions */}
              <div
                className={cn(
                  'rounded-xl border divide-y',
                  darkMode
                    ? 'bg-zinc-900/50 border-zinc-800 divide-zinc-800'
                    : 'bg-zinc-50/60 border-zinc-200/90 divide-zinc-200/80'
                )}
              >
                <div className="px-3 py-1.5 flex items-center justify-between gap-2">
                  <span
                    className="text-zinc-600 dark:text-zinc-300 truncate max-w-[270px]"
                    title={battery.connection_error || battery.lock_backend_label}
                  >
                    Laptop: {battery.system.manufacturer} ·{' '}
                    {battery.connection_phase === 'connected'
                      ? 'Connected'
                      : battery.connection_phase === 'disconnected'
                        ? 'Disconnected'
                        : battery.connection_phase === 'error'
                          ? 'Error'
                          : 'Read-only'}
                  </span>
                  <button
                    type="button"
                    onClick={handleRefreshHardware}
                    disabled={refreshingHw}
                    className="font-mono-tabular text-[10px] inline-flex items-center gap-1 hover:text-emerald-500 cursor-pointer shrink-0"
                    title="Re-check battery connection"
                  >
                    <RefreshCw className={cn('w-2.5 h-2.5', refreshingHw && 'animate-spin')} />
                    <span>Refresh</span>
                  </button>
                </div>

                <div
                  className="px-3 py-1.5 flex items-center justify-between"
                  title="Unique ID for this PC"
                >
                  <span className="text-zinc-600 dark:text-zinc-300">Device ID</span>
                  <button
                    type="button"
                    onClick={handleCopyHwid}
                    className="font-mono-tabular text-[10px] inline-flex items-center gap-1 hover:text-emerald-500 cursor-pointer"
                  >
                    <span>{boot.hwid.hwid}</span>
                    {copiedHwid ? (
                      <Check className="w-3 h-3 text-emerald-500" />
                    ) : (
                      <Copy className="w-3 h-3" />
                    )}
                  </button>
                </div>

                <div className="px-3 py-1.5 flex items-center justify-between">
                  <button
                    type="button"
                    onClick={async () => {
                      if (!confirmReset) {
                        setConfirmReset(true);
                        window.setTimeout(() => setConfirmReset(false), 3000);
                        return;
                      }
                      const reset = await api.wipeLocalData();
                      setSettings(reset);
                      setCustomPctInput('');
                      setConfirmReset(false);
                    }}
                    className={cn(
                      'px-2 py-0.5 rounded border text-[10px] font-semibold cursor-pointer transition-colors',
                      confirmReset
                        ? 'bg-rose-600 border-rose-600 text-white'
                        : darkMode
                          ? 'bg-zinc-900 border-zinc-700 text-zinc-300 hover:border-rose-500/60 hover:text-rose-400'
                          : 'bg-white border-zinc-200 text-zinc-700 hover:border-rose-300 hover:text-rose-600'
                    )}
                  >
                    {confirmReset ? 'Confirm Reset' : 'Reset settings'}
                  </button>

                  <span
                    className={cn(
                      'font-mono-tabular text-[10px] inline-flex items-center gap-1.5 select-none cursor-default',
                      otaStage ? otaStage.text : 'text-zinc-400'
                    )}
                    title="Updates are handled automatically"
                  >
                    <span
                      className={cn(
                        'w-1.5 h-1.5 rounded-full',
                        otaStage ? otaStage.dot : 'bg-emerald-500/70'
                      )}
                    />
                    <span>{otaStage?.label || 'Auto updates'}</span>
                  </span>
                </div>
              </div>
            </div>
          )}

          {settingsTab === 'terms' && (
            <div className="flex-1 px-3.5 py-2.5 overflow-y-auto space-y-2.5 text-[11px] leading-relaxed">
              <div className="font-bold text-xs">Terms of Use &amp; Liability Disclaimer</div>
              <div
                className={cn(
                  'rounded-lg border p-2.5 space-y-2',
                  darkMode ? 'bg-zinc-900/50 border-zinc-800' : 'bg-zinc-50/70 border-zinc-200/90'
                )}
              >
                <div>
                  <div className="font-semibold text-[11px]">1. &ldquo;AS IS&rdquo; Utility</div>
                  <p className="text-zinc-500 dark:text-zinc-400">
                    BLE (Battery Lock Engine) is built by <strong>Gaurav Patil</strong> (&ldquo;By
                    Dev, For Dev&rdquo;) and is provided strictly <strong>&ldquo;AS IS&rdquo;</strong>{' '}
                    without warranties of any kind.
                  </p>
                </div>
                <div>
                  <div className="font-semibold text-[11px]">2. Battery &amp; Power Control</div>
                  <p className="text-zinc-500 dark:text-zinc-400">
                    BLE interacts with your laptop&apos;s built-in battery controller and Windows
                    power settings. By using BLE, you agree that Gaurav Patil is{' '}
                    <strong>not responsible or liable</strong> for any battery wear, system
                    behavior, hardware issue, or data loss.
                  </p>
                </div>
                <div>
                  <div className="font-semibold text-[11px]">3. Automatic Updates</div>
                  <p className="text-zinc-500 dark:text-zinc-400">
                    BLE automatically checks for official updates when opened, waits until you are
                    idle before restarting, and restores the previous working version if an update
                    fails to start cleanly.
                  </p>
                </div>
                <div>
                  <div className="font-semibold text-[11px]">4. Permitted Scope</div>
                  <p className="text-zinc-500 dark:text-zinc-400">
                    Licensed for personal and authorized Windows laptops. Please verify your charge
                    limit settings before unplugging for travel.
                  </p>
                </div>
              </div>
            </div>
          )}

          {settingsTab === 'privacy' && (
            <div className="flex-1 px-3.5 py-2.5 overflow-y-auto space-y-2.5 text-[11px] leading-relaxed">
              <div className="font-bold text-xs">Privacy Guarantee</div>
              <div
                className={cn(
                  'rounded-lg border p-2.5 space-y-2',
                  darkMode ? 'bg-zinc-900/50 border-zinc-800' : 'bg-zinc-50/70 border-zinc-200/90'
                )}
              >
                <div>
                  <div className="font-semibold text-[11px]">1. Local-First Operation</div>
                  <p className="text-zinc-500 dark:text-zinc-400">
                    BLE runs locally on your PC. Your battery readings, charge limits, and
                    preferences stay on your device and are never uploaded.
                  </p>
                </div>
                <div>
                  <div className="font-semibold text-[11px]">2. Zero Telemetry &amp; Zero Ads</div>
                  <p className="text-zinc-500 dark:text-zinc-400">
                    No usage analytics, no ad networks, no background tracking, and no personal file
                    access of any kind.
                  </p>
                </div>
                <div>
                  <div className="font-semibold text-[11px]">3. Quiet Update Checks</div>
                  <p className="text-zinc-500 dark:text-zinc-400">
                    Automatic update checks run only when you open the app UI and fetch official
                    verified releases over HTTPS without sending personal data.
                  </p>
                </div>
                <div>
                  <div className="font-semibold text-[11px]">4. Full User Control</div>
                  <p className="text-zinc-500 dark:text-zinc-400">
                    You can clear all locally saved preferences at any time using{' '}
                    <strong>Reset settings</strong> inside Settings.
                  </p>
                </div>
              </div>
            </div>
          )}

          {settingsTab === 'aou' && (
            <div className="flex-1 px-3.5 py-2.5 overflow-y-auto space-y-2.5 text-[11px] leading-relaxed">
              <div className="font-bold text-xs">Acceptable Use (AOU) &amp; Device ID Policy</div>
              <div
                className={cn(
                  'rounded-lg border p-2.5 space-y-2',
                  darkMode ? 'bg-zinc-900/50 border-zinc-800' : 'bg-zinc-50/70 border-zinc-200/90'
                )}
              >
                <div>
                  <div className="font-semibold text-[11px]">1. Authorized Usage</div>
                  <p className="text-zinc-500 dark:text-zinc-400">
                    You may use BLE freely on your personal or authorized Windows laptops to manage
                    battery charge limits and view battery health.
                  </p>
                </div>
                <div>
                  <div className="font-semibold text-[11px]">2. Official Releases Only</div>
                  <p className="text-zinc-500 dark:text-zinc-400">
                    Only official verified releases and automatic updates from the publisher are
                    supported. Tampered or unofficial copies are not permitted.
                  </p>
                </div>
                <div>
                  <div className="font-semibold text-[11px]">3. Anti-Tampering Rules</div>
                  <p className="text-zinc-500 dark:text-zinc-400">
                    Modifying application files, bypassing security checks, spoofing Device IDs, or
                    redistributing altered builds is strictly prohibited.
                  </p>
                </div>
                <div>
                  <div className="font-semibold text-[11px]">4. Device ID Enforcement</div>
                  <p className="text-zinc-500 dark:text-zinc-400">
                    Tampering violations trigger a <strong>permanent Device ID ban</strong> blocking
                    application access and future updates.
                  </p>
                </div>
              </div>
            </div>
          )}

          {/* Settings Footer */}
          <footer
            className={cn(
              'px-3.5 py-2 border-t flex items-center justify-between text-[10px]',
              darkMode
                ? 'border-zinc-800/80 bg-zinc-900/40 text-zinc-400'
                : 'border-zinc-100 bg-zinc-50/80 text-zinc-500'
            )}
          >
            <span>
              Gaurav Patil · BLE
              {(boot.rescue.safe_mode || boot.rescue.healed_count > 0) && (
                <span
                  className="ml-1.5 text-emerald-500 font-semibold"
                  title={
                    boot.rescue.last_rescue_reason || 'Auto-recovery active'
                  }
                >
                  · {boot.rescue.safe_mode ? 'Safe Mode' : 'Recovered'}
                </span>
              )}
            </span>
            <div className="flex items-center gap-2.5">
              {(
                [
                  { id: 'terms', label: 'Terms' },
                  { id: 'privacy', label: 'Privacy' },
                  { id: 'aou', label: 'AOU' },
                ] as const
              ).map((link) => (
                <button
                  key={link.id}
                  type="button"
                  onClick={() => setSettingsTab(link.id)}
                  className={cn(
                    'cursor-pointer hover:text-emerald-500 transition-colors',
                    settingsTab === link.id && 'text-emerald-500 font-semibold'
                  )}
                >
                  {link.label}
                </button>
              ))}
            </div>
          </footer>
        </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
