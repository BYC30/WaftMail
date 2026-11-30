import { PressButton } from "@/components/motion/PressButton";
import { cn } from "@/lib/cn";

export function MailListError({ onRetry, centered }: { onRetry: () => void; centered: boolean }) {
  return (
    <div className={cn(
      "flex items-center gap-2.5 text-[13px] text-[var(--waftmail-ink-2)]",
      centered ? "flex-1 flex-col justify-center px-4" :
        "mx-3 my-2 justify-between rounded-lg bg-[var(--waftmail-wash)] px-3 py-1.5"
    )}>
      <span role="alert">邮件列表加载失败</span>
      <PressButton variant="subtle" aria-label="重试加载邮件" onClick={onRetry}>
        重试
      </PressButton>
    </div>
  );
}
