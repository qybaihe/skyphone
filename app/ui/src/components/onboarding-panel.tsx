import {
  Check,
  CheckCircle2,
  Loader2,
  Play,
  RefreshCw,
  RotateCw,
  Smartphone,
  Sparkles,
  Terminal,
  Usb,
} from "lucide-react";
import { ShimmerButton } from "@/components/motion/shimmer-button";
import { SpotlightCard } from "@/components/motion/spotlight-card";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { translate } from "@/lib/i18n";
import type { DesktopState, StepView } from "@/lib/types";
import { cn } from "@/lib/utils";

interface OnboardingPanelProps {
  state: DesktopState;
  onStartOAuth: () => void;
  onCancelOAuth: () => void;
  onImportCodex: () => void;
  onRefreshDevices: () => void;
  onSelectDevice: (id: string) => void;
  onPreview: () => void;
  onStartAction: () => void;
  onUseDefault: () => void;
}

function StepShell({
  index,
  step,
  children,
  trailing,
  dataTestId,
  keepDescription = false,
}: {
  index: number;
  step: StepView;
  children?: React.ReactNode;
  trailing?: React.ReactNode;
  dataTestId: string;
  keepDescription?: boolean;
}) {
  return (
    <SpotlightCard
      data-testid={dataTestId}
      className={cn(
        "rounded-xl border p-3.5 transition-all duration-200 ease-out",
        step.state === "current" &&
          "border-zinc-900/25 bg-card shadow-[0_0_0_3px_rgba(9,9,11,0.04),var(--shadow-card)] dark:border-white/25 dark:shadow-[0_0_0_3px_rgba(255,255,255,0.05)]",
        step.state === "done" && "border-border bg-secondary/45",
        step.state === "dimmed" && "border-border/70 bg-card/60 opacity-65",
        step.state === "warning" && "border-warning/30 bg-warning-soft",
      )}
    >
      <div className="flex items-start gap-2.5">
        <span
          className={cn(
            "flex h-5 w-5 shrink-0 items-center justify-center rounded-full text-[10.5px] font-semibold tabular",
            step.state === "current" && "bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-950",
            step.state === "done" && "border border-border bg-card text-foreground",
            step.state === "warning" && "bg-warning text-white dark:text-zinc-950",
            step.state === "dimmed" && "border border-border bg-secondary text-muted-foreground",
          )}
        >
          {step.state === "done" ? <Check className="h-3 w-3" /> : index}
        </span>
        <div className="min-w-0 flex-1">
          <div className="text-[12.5px] font-semibold leading-snug text-foreground">{step.title}</div>
          <div className={cn(
            "mt-0.5 break-words text-[11px] leading-relaxed text-muted-foreground",
            !keepDescription && "step-desc",
          )}>
            {step.desc}
          </div>
        </div>
        {trailing}
      </div>
      {children && <div className="mt-3 space-y-2">{children}</div>}
    </SpotlightCard>
  );
}

export function OnboardingPanel({
  state,
  onStartOAuth,
  onCancelOAuth,
  onImportCodex,
  onRefreshDevices,
  onSelectDevice,
  onPreview,
  onStartAction,
  onUseDefault,
}: OnboardingPanelProps) {
  const { onboarding } = state.view;
  const t = (key: string) => translate(state.i18n, key);

  return (
    <div id="onboarding-panel" className="flex min-h-0 flex-1 flex-col overflow-y-auto p-4">
      <div className="mb-4">
        <h1 className="text-[20px] font-semibold leading-tight tracking-[-0.025em] text-foreground">
          {onboarding.title}
        </h1>
        <p className="mt-1 text-[12px] leading-relaxed text-muted-foreground">
          {onboarding.subtitle}
        </p>
      </div>

      <ol className="m-0 flex list-none flex-col gap-2.5 p-0">
        <StepShell
          dataTestId="step-account"
          keepDescription={onboarding.show_default}
          index={1}
          step={onboarding.account}
          trailing={
            onboarding.show_default ? (
              <Button id="account-use-default" variant="secondary" size="sm"
                className="h-6 shrink-0 px-2 text-[11px]" onClick={onUseDefault}>
                {t("settings.useDefault")}
              </Button>
            ) : onboarding.account_done && onboarding.account.state !== "warning" ? (
              <CheckCircle2 className="h-4 w-4 shrink-0 text-foreground" />
            ) : undefined
          }
        >
          {onboarding.show_auth_actions && (
            <>
              {!onboarding.oauth_waiting ? (
                <>
                  <ShimmerButton id="login-btn" className="w-full" onClick={onStartOAuth}>
                    <Sparkles className="h-3.5 w-3.5" />
                    <span className="truncate">{t("onboarding.step.account.signIn")}</span>
                  </ShimmerButton>
                  {onboarding.codex_available && (
                    <Button
                      id="codex-btn"
                      variant="secondary"
                      className="w-full"
                      onClick={onImportCodex}
                    >
                      <Terminal className="h-3.5 w-3.5" />
                      <span className="truncate">{t("onboarding.step.account.importCodex")}</span>
                    </Button>
                  )}
                </>
              ) : (
                <div className="flex items-center gap-2 rounded-lg border border-border bg-secondary/70 px-2.5 py-2 text-[11.5px] text-foreground">
                  <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin" />
                  <span className="min-w-0 flex-1 leading-snug">
                    {t("onboarding.step.account.waiting")}
                  </span>
                  <Button variant="ghost" size="sm" onClick={onCancelOAuth} className="shrink-0">
                    {t("onboarding.step.account.cancel")}
                  </Button>
                </div>
              )}
            </>
          )}

          {onboarding.show_reauth && (
            <ShimmerButton id="reauth-btn" className="w-full" onClick={onStartOAuth}>
              <Sparkles className="h-3.5 w-3.5" />
              <span>{t("onboarding.step.account.reauth")}</span>
            </ShimmerButton>
          )}

          {onboarding.account_done && (
            <div className="flex items-center gap-2 rounded-lg border border-border bg-card px-2.5 py-1.5">
              <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-zinc-900 text-[10px] font-semibold text-white dark:bg-zinc-100 dark:text-zinc-950">
                {onboarding.account_initial}
              </span>
              <span className="min-w-0 flex-1 truncate text-[11.5px] text-muted-foreground">
                {onboarding.account_email}
              </span>
              <Badge variant={onboarding.unpaid ? "warning" : "secondary"}>
                {onboarding.plan_label}
              </Badge>
            </div>
          )}
        </StepShell>

        <StepShell
          dataTestId="step-device"
          index={2}
          step={onboarding.device}
          trailing={
            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  id="refresh-devices-btn"
                  variant="ghost"
                  size="icon-sm"
                  disabled={onboarding.refreshing}
                  onClick={onRefreshDevices}
                  aria-label={t("toolbar.refresh")}
                >
                  <RefreshCw className={cn(onboarding.refreshing && "animate-spin")} />
                </Button>
              </TooltipTrigger>
              <TooltipContent>{t("toolbar.refresh")}</TooltipContent>
            </Tooltip>
          }
        >
          {onboarding.refreshing && onboarding.devices.length === 0 ? (
            <div className="space-y-1.5">
              <Skeleton className="h-11 w-full" />
              <Skeleton className="h-11 w-full" />
            </div>
          ) : onboarding.devices.length > 0 ? (
            <div
              className="max-h-[156px] space-y-1.5 overflow-y-auto pr-0.5"
              id="device-list"
            >
              {onboarding.devices.map((d) => (
                <button
                  key={d.id}
                  type="button"
                  disabled={!d.selectable}
                  onClick={() => onSelectDevice(d.id)}
                  title={d.hint}
                  className={cn(
                    "flex w-full items-center gap-2.5 rounded-lg border px-2.5 py-2 text-left transition-colors duration-150",
                    d.is_selected
                      ? "border-zinc-900/30 bg-card shadow-sm dark:border-white/30"
                      : "border-border bg-card/70",
                    d.selectable ? "hover:bg-accent" : "cursor-default opacity-80",
                  )}
                >
                  <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md border border-border bg-secondary text-muted-foreground">
                    <Smartphone className="h-3.5 w-3.5" />
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-[12px] font-medium text-foreground">
                      {d.name}
                    </span>
                    <span className="block truncate text-[10.5px] text-muted-foreground">
                      {d.detail}
                    </span>
                  </span>
                  {d.is_selected ? (
                    <Check className="h-3.5 w-3.5 shrink-0 text-foreground" />
                  ) : (
                    <Badge
                      variant={
                        d.status === "unauthorized"
                          ? "warning"
                          : d.is_online
                            ? "secondary"
                            : "outline"
                      }
                      className="shrink-0 text-[10px]"
                    >
                      {d.is_online ? d.connection_label : d.status_label}
                    </Badge>
                  )}
                </button>
              ))}
            </div>
          ) : (
            <div className="space-y-1.5 rounded-lg bg-secondary/60 px-2.5 py-2 text-[11px] leading-relaxed text-muted-foreground">
              <div className="flex items-start gap-2">
                <Usb className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                <span>{t("device.emptyTips.android")}</span>
              </div>
              {(state.view.windows_iphone_usb || navigator.userAgent.includes("Macintosh")) && (
                <div className="flex items-start gap-2">
                  <Smartphone className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                  <span>{t(state.view.windows_iphone_usb ? "device.iosWindows" : "device.emptyTips.ios")}</span>
                </div>
              )}
            </div>
          )}
        </StepShell>

        <StepShell dataTestId="step-start" index={3} step={onboarding.start}>
          {state.view.auth_required ? (
            <>
              <ShimmerButton
                id="preview-btn"
                className="w-full"
                disabled={!onboarding.can_preview}
                onClick={onPreview}
              >
                <Play className="h-3.5 w-3.5 fill-current" />
                <span className="truncate">{onboarding.preview_label}</span>
              </ShimmerButton>
              <Button
                id="connect-btn"
                variant="outline"
                size="sm"
                className="h-7 w-full gap-1.5 text-[11.5px] font-medium"
                disabled={onboarding.start_disabled}
                onClick={onStartAction}
              >
                <Sparkles className="h-3 w-3" />
                <span className="truncate">{onboarding.start_label}</span>
              </Button>
            </>
          ) : (
            <ShimmerButton
              id="connect-btn"
              className="w-full"
              disabled={onboarding.start_disabled}
              onClick={onStartAction}
            >
              {state.view.phase === "error" ? (
                <RotateCw className="h-3.5 w-3.5" />
              ) : (
                <Play className="h-3.5 w-3.5 fill-current" />
              )}
              <span className="truncate">{onboarding.start_label}</span>
            </ShimmerButton>
          )}
        </StepShell>
      </ol>
    </div>
  );
}
