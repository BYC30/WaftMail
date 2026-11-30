import * as Tooltip from "@radix-ui/react-tooltip";
import type { ButtonHTMLAttributes, ReactNode } from "react";
import { cn } from "@/lib/cn";

interface PressButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  tooltip?: string;
  shortcut?: string;
  variant?: "ghost" | "subtle" | "primary" | "danger";
  size?: "sm" | "md" | "icon";
  children: ReactNode;
}

export function PressButton({
  tooltip,
  shortcut,
  variant = "ghost",
  size = "sm",
  className,
  children,
  ...rest
}: PressButtonProps) {
  const btn = (
    <button
      type="button"
      // Icon-only buttons would otherwise have no name for VoiceOver; the tooltip is it.
      aria-label={tooltip}
      className={cn(
        "inline-flex items-center justify-center gap-1.5 rounded-lg font-medium press-scale disabled:opacity-45 disabled:pointer-events-none select-none cursor-default focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--waftmail-accent)]",
        size === "sm" && "h-7 px-2.5 text-[12px]",
        size === "md" && "h-8 px-3 text-[13px]",
        size === "icon" && "h-7 w-7 p-0",
        variant === "ghost" &&
          "text-[var(--waftmail-ink-2)] hover:bg-[var(--waftmail-wash)] hover:text-[var(--waftmail-ink)]",
        variant === "subtle" &&
          "border border-[var(--waftmail-border-subtle)] bg-[var(--waftmail-wash)] text-[var(--waftmail-ink)] hover:bg-[var(--waftmail-wash-strong)]",
        variant === "primary" &&
          "bg-[var(--waftmail-accent)] text-white hover:brightness-105 shadow-[var(--waftmail-shadow-sm)]",
        variant === "danger" &&
          "text-[var(--waftmail-red)] hover:bg-[rgba(229,72,77,0.1)]",
        className
      )}
      {...rest}
    >
      {children}
    </button>
  );

  if (!tooltip) return btn;

  return (
    <Tooltip.Root delayDuration={380}>
      <Tooltip.Trigger asChild>{btn}</Tooltip.Trigger>
      <Tooltip.Portal>
        <Tooltip.Content
          sideOffset={6}
          className="waftmail-tooltip-content z-[230] flex items-center gap-1.5 rounded-md border border-[var(--waftmail-border-strong)] bg-[var(--waftmail-surface-elevated)] px-2 py-1 text-[11px] font-medium text-[var(--waftmail-ink)] shadow-[var(--waftmail-shadow-md)]"
        >
          <span>{tooltip}</span>
          {shortcut && (
            <kbd className="rounded bg-[var(--waftmail-wash-strong)] px-1 py-0.5 font-mono text-[10px] text-[var(--waftmail-ink-2)]">
              {shortcut}
            </kbd>
          )}
        </Tooltip.Content>
      </Tooltip.Portal>
    </Tooltip.Root>
  );
}
