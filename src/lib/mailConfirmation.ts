import { create } from "zustand";
import { toast } from "sonner";
import { api } from "@/lib/tauri";
import type { AttachmentInfo } from "@/types/mail";

interface Confirmation {
  title: string;
  reason: string;
  rows: { label: string; value: string }[];
  cancel: string;
  accept: string;
}

export const useMailConfirmation = create<{
  current: (Confirmation & { finish: (accepted: boolean) => void }) | null;
}>(() => ({ current: null }));

export function confirmMailAction(options: Confirmation): Promise<boolean> {
  if (useMailConfirmation.getState().current) return Promise.resolve(false);
  return new Promise((resolve) => {
    const finish = (accepted: boolean) => {
      useMailConfirmation.setState({ current: null });
      resolve(accepted);
    };
    useMailConfirmation.setState({ current: { ...options, finish } });
  });
}

export async function openMailLink(messageId: string, href: string, display: string) {
  try {
    const url = new URL(href);
    const open = (confirmed: boolean) => api.openMailLink(messageId, url.href, display, confirmed);
    const reason = await open(false);
    if (!reason) return;
    const rows = [{ label: "实际地址", value: url.href }];
    if (url.host) {
      const preview = await api.previewMailLink(url.href).catch(() => null);
      rows.unshift({ label: "目标网站", value: preview?.unknownDestination ? "最终网站未知" : preview?.host || url.host });
      if (preview?.via) rows.push({ label: "中转网站", value: preview.via });
    }
    if (await confirmMailAction({ title: "打开这个链接？", reason, rows, cancel: "返回邮件", accept: "继续打开" })) {
      await open(true);
    }
  } catch (e) {
    toast.error(String(e));
  }
}

export async function openMailAttachment(att: AttachmentInfo) {
  const open = (confirmed: boolean) => api.openAttachment(att.id, confirmed);
  const reason = await open(false);
  if (reason) {
    const accepted = await confirmMailAction({
      title: "用系统应用打开附件？", reason,
      rows: [{ label: "文件名", value: att.filename }, { label: "文件类型", value: att.mimeType }],
      cancel: "返回邮件", accept: "继续打开",
    });
    if (!accepted) return;
    await open(true);
  }
  toast.success("已交给系统应用打开");
}
