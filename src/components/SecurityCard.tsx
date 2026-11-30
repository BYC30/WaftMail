import { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  ShieldCheck,
  ShieldAlert,
  Sparkles,
  RefreshCw,
  AlertTriangle,
  Ban,
  Settings2,
  X,
  ChevronRight,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "@/lib/tauri";
import { confirmMailAction } from "@/lib/mailConfirmation";
import { useWaftmailSelect } from "@/store/useWaftmailStore";
import { PressButton } from "@/components/motion/PressButton";
import { SPRING_GENTLE, TRANSITION_FAST } from "@/lib/motion";
import { cn } from "@/lib/cn";
import type { MessageDetail, SecurityAnalysis, SenderDomainAuth } from "@/types/mail";

function healthStatusText(
  val: boolean | null | undefined,
  yes = "正常",
  no = "缺失"
): { text: string; tone: "ok" | "bad" | "muted" } {
  if (val === true) return { text: yes, tone: "ok" };
  if (val === false) return { text: no, tone: "bad" };
  return { text: "未知", tone: "muted" };
}

function summarizeReasons(analysis: SecurityAnalysis): string {
  const tags: string[] = [];
  for (const f of analysis.findings) {
    if (f.severity === "info") continue;
    if (f.category === "homoglyph" && !tags.includes("同形字伪装")) {
      tags.push("同形字伪装");
    } else if (f.id.startsWith("brand-")) {
      // Only danger-level evidence is called impersonation; a mere brand mention is "to verify".
      const tag = f.severity === "danger" ? "仿冒品牌" : "品牌存疑";
      if (!tags.includes(tag)) tags.push(tag);
    } else if (f.category === "link" && !tags.includes("异常链接")) {
      tags.push("异常链接");
    } else if (f.category === "domain" && !tags.includes("域名异常")) {
      tags.push("域名异常");
    } else if (f.category === "content" && !tags.includes("社工话术")) {
      tags.push("社工话术");
    }
    if (tags.length >= 3) break;
  }
  return tags.length > 0 ? tags.join(" · ") : analysis.summary;
}

export function SecurityCard({
  message,
  expanded = true,
  blockedTrackers = 0,
  trackerVendors = [],
  onLocalAnalysis,
}: {
  message: MessageDetail;
  expanded?: boolean;
  blockedTrackers?: number;
  trackerVendors?: string[];
  onLocalAnalysis?: (analysis: SecurityAnalysis) => void;
}) {
  const { id: messageId, securityAnalysis: initialAnalysis } = message;
  const {
    accounts,
    aiConfig,
    setSettingsOpen,
    refreshAll,
  } = useWaftmailSelect(
    "accounts",
    "aiConfig",
    "setSettingsOpen",
    "refreshAll"
  );
  const [analysis, setAnalysis] = useState<SecurityAnalysis | null>(initialAnalysis ?? null);
  const [loading, setLoading] = useState(false);
  const [aiLoading, setAiLoading] = useState(false);
  const [aiError, setAiError] = useState(false);
  const [moving, setMoving] = useState(false);
  const [modalOpen, setModalOpen] = useState(false);
  const authKey = JSON.stringify([messageId, message.bodyVersion, message.from.email, message.subject, message.rfcMessageId]);
  const [authCheck, setAuthCheck] = useState<{ key: string; result: SenderDomainAuth | "pending" } | null>(null);
  const request = useRef(0);
  const auth = authCheck?.key === authKey ? authCheck.result : null;
  const account = accounts.find((item) => item.id === message.accountId);
  const canVerify = !message.isDraft && account?.authMethod === "oauth" && ["gmail", "outlook"].includes(account.provider);
  const authLabel = auth === "providerDmarcFail" ? "发件域验证失败"
    : auth === "providerDmarcPass" || auth === "alignedDkimPass" ? "发件域已验证" : "发件身份未验证";
  const verifySender = async () => {
    const ticket = ++request.current;
    setAuthCheck({ key: authKey, result: "pending" });
    try {
      const result = await api.verifySenderDomain(messageId);
      if (request.current === ticket) setAuthCheck({ key: authKey, result });
    } catch (error) {
      if (request.current === ticket) {
        setAuthCheck(null);
        toast.error(String(error));
      }
    }
  };

  useEffect(() => {
    let cancelled = false;
    setAnalysis(initialAnalysis ?? null);
    setAiError(false);
    const autoAi = !!(expanded && !message.isSpam && aiConfig?.enabled && aiConfig.autoAnalyzePhishing);
    const checkLocal = expanded && !initialAnalysis;
    setLoading(checkLocal);
    setAiLoading(autoAi);
    if (!checkLocal && !autoAi) {
      return;
    }
    const fetchLocal = checkLocal
      ? api.analyzeEmailSecurity(messageId, false, false)
      : Promise.resolve(initialAnalysis);
    void fetchLocal
      .then((res) => {
        if (!cancelled && res?.messageId === messageId) {
          setAnalysis(res);
          if (checkLocal) onLocalAnalysis?.(res);
        }
      })
      .catch(() => {})
      .finally(() => { if (!cancelled) setLoading(false); });
    if (autoAi) void fetchLocal
      .then(() => api.analyzeEmailSecurity(messageId, false, true))
      .then((res) => { if (!cancelled && res.messageId === messageId) setAnalysis(res); })
      .catch(() => { if (!cancelled) setAiError(true); })
      .finally(() => { if (!cancelled) setAiLoading(false); });
    return () => { cancelled = true; };
  }, [messageId, initialAnalysis, expanded, message.isSpam, aiConfig, onLocalAnalysis]);

  const handleReanalyze = async (withAi: boolean) => {
    if (withAi && !aiConfig?.enabled) {
      toast.info("请先在「设置 → AI 助手」启用并配置模型");
      setModalOpen(false);
      setSettingsOpen(true, "ai");
      return;
    }
    if (withAi) {
      const accepted = await confirmMailAction({
        title: "将脱敏摘录用于 AI 复核？",
        reason: "会发送发件域名、脱敏主题与正文摘录、链接域名和本地规则名称。AI 只提供复核意见。",
        rows: [
          { label: "服务", value: aiConfig?.baseUrl ?? "" },
          { label: "模型", value: aiConfig?.model ?? "" },
        ],
        cancel: "返回邮件",
        accept: "开始复核",
      });
      if (!accepted) return;
      setAiError(false);
      setAiLoading(true);
    }
    else setLoading(true);

    try {
      const res = await api.analyzeEmailSecurity(messageId, true, withAi);
      setAnalysis(res);
      if (withAi) toast.success("已获取 AI 复核意见");
      else if (res.domainHealth.checkedLive) toast.success("已查询发件域名记录");
      else toast.info("域名记录暂不可用");
    } catch (e) {
      if (withAi) setAiError(true);
      toast.error(String(e));
    } finally {
      setAiLoading(false);
      setLoading(false);
    }
  };

  const handleSpam = async (spam: boolean) => {
    if (moving) return;
    setMoving(true);
    try {
      if (spam && !await confirmMailAction({
        title: "将这封邮件移入垃圾邮件？",
        reason: "此操作只影响下面这封邮件。",
        rows: [
          { label: "主题", value: message.subject },
          { label: "发件人", value: message.from.email },
        ],
        cancel: "返回邮件",
        accept: "移入垃圾邮件",
      })) return;
      await api.setMessageSpam(messageId, spam);
      setModalOpen(false);
      if (spam) {
        toast.success("已将这封邮件移入垃圾邮件", {
          duration: 7000,
          action: {
            label: "撤销",
            onClick: async () => {
              try {
                if (await api.undoMessageSpam(messageId)) {
                  await refreshAll();
                  toast.success("已恢复原位置");
                } else {
                  toast.info("撤销期已结束，可在垃圾邮件中恢复这封邮件。");
                }
              } catch (e) {
                toast.error(String(e));
              }
            },
          },
        });
      } else {
        toast.success("已移回收件箱");
      }
      await refreshAll();
    } catch (e) {
      toast.error(String(e));
    } finally {
      setMoving(false);
    }
  };

  const trackerLabel = trackerVendors.includes("微型远程图片") ? "疑似追踪资源" : "追踪像素";
  const blockedLabel = `已拦截 ${blockedTrackers} 个${trackerLabel}`;
  const vendorTitle =
    blockedTrackers > 0 && trackerVendors.length > 0
      ? `已拦截${trackerLabel}（${trackerVendors.join("、")}）`
      : undefined;

  if (!analysis && loading) {
    return (
      <div
        title={vendorTitle}
        className="inline-flex max-w-full items-center gap-1.5 rounded-full border border-[var(--waftmail-border-subtle)] bg-[var(--waftmail-wash)] px-2.5 py-1 text-[11px] text-[var(--waftmail-ink-3)]"
      >
        <ShieldCheck className="w-3.5 h-3.5 animate-pulse shrink-0" />
        <span className="shrink-0">安全核验中…</span>
        {blockedTrackers > 0 && (
          <>
            <span className="opacity-50 shrink-0">·</span>
            <span className="truncate">{blockedLabel}</span>
          </>
        )}
      </div>
    );
  }

  if (!analysis) {
    if (blockedTrackers > 0) {
      return (
        <div
          title={vendorTitle}
          className="inline-flex max-w-full items-center gap-1.5 rounded-full border border-[var(--waftmail-border-subtle)] bg-[var(--waftmail-wash)] px-2.5 py-1 text-[11px] text-[var(--waftmail-ink-3)]"
        >
          <ShieldCheck className="w-3.5 h-3.5 text-[var(--waftmail-green)] shrink-0" />
          <span className="truncate">本封邮件的风险检查暂不可用 · {blockedLabel}</span>
        </div>
      );
    }
    return <span className="text-xs text-[var(--waftmail-ink-3)]">本封邮件的风险检查暂不可用</span>;
  }

  const isDanger = analysis.riskLevel === "danger";
  const isCaution = analysis.riskLevel === "caution";
  const isSafe = analysis.riskLevel === "safe";

  const mxState = healthStatusText(analysis.domainHealth.hasMx);
  const spfState = healthStatusText(analysis.domainHealth.hasSpf, "已设", "缺失");
  const dmarcState = analysis.domainHealth.dmarcPolicy
    ? {
        text: analysis.domainHealth.dmarcPolicy === "reject" ? "严格" : "宽松",
        tone: "ok" as const,
      }
    : healthStatusText(
        // "缺失" only when the lookup succeeded and found no record; a failed lookup is unknown.
        analysis.domainHealth.dmarcFound === false ? false : null,
        "已设",
        "缺失"
      );
  // Plain internationalised domains are normal; only flag the punycode form on a homoglyph hit.
  const hasHomoglyph = analysis.findings.some(
    (f) => f.category === "homoglyph" && f.severity !== "info"
  );
  const aiStatus = aiLoading ? "AI 复核中…" : aiError ? "AI 复核暂不可用" : null;

  return (
    <>
      {isSafe ? (
        /* Whisper-quiet single pill on normal safe emails */
        <button
          type="button"
          title={vendorTitle}
          onClick={() => setModalOpen(true)}
          className="inline-flex max-w-full items-center gap-1.5 rounded-full border border-[var(--waftmail-border-subtle)] bg-[var(--waftmail-wash)] hover:bg-[var(--waftmail-wash-strong)] px-2.5 py-1 text-[11px] font-medium text-[var(--waftmail-ink-2)] transition-colors press-scale cursor-default"
        >
          {auth === "providerDmarcFail"
            ? <ShieldAlert className="w-3.5 h-3.5 text-[var(--waftmail-amber)] shrink-0" />
            : <ShieldCheck className="w-3.5 h-3.5 text-[var(--waftmail-green)] shrink-0" />}
          <span className="shrink-0">
            {auth === "providerDmarcFail" ? "发件域验证失败" : "未发现明显风险"}
          </span>
          <span className="truncate text-[var(--waftmail-ink-3)]">· {auth === "providerDmarcFail" ? "请核对发件地址" : authLabel}</span>
          {blockedTrackers > 0 && (
            <>
              <span className="text-[var(--waftmail-ink-3)] opacity-50 shrink-0">
                ·
              </span>
              <span className="text-[var(--waftmail-ink-3)] font-normal truncate">
                {blockedLabel}
              </span>
            </>
          )}
          <ChevronRight className="w-3 h-3 text-[var(--waftmail-ink-3)] shrink-0" />
        </button>
      ) : (
        /* Compact 1-line alert bar — never pushes email body off screen */
        <div
          className={cn(
            "rounded-xl border px-3.5 py-2 flex flex-wrap items-center justify-between gap-2 transition-colors",
            isDanger
              ? "border-[rgba(220,38,38,0.22)] bg-[rgba(220,38,38,0.06)]"
              : "border-[rgba(217,119,6,0.22)] bg-[rgba(217,119,6,0.06)]"
          )}
        >
          <div className="flex items-center gap-2 min-w-0">
            {isDanger ? (
              <ShieldAlert className="w-4 h-4 text-[var(--waftmail-red)] shrink-0" />
            ) : (
              <AlertTriangle className="w-4 h-4 text-[var(--waftmail-amber)] shrink-0" />
            )}
            <span
              className={cn(
                "text-[12.5px] font-semibold shrink-0",
                isDanger ? "text-[var(--waftmail-red)]" : "text-[var(--waftmail-amber)]"
              )}
            >
              {isDanger ? "高危钓鱼风险" : "需谨慎核实"}
            </span>
            <span className="text-[12px] text-[var(--waftmail-ink-2)] truncate">
              {summarizeReasons(analysis)}
              {auth === "providerDmarcFail" && " · 发件域验证失败"}
              {blockedTrackers > 0 ? ` · ${blockedLabel}` : ""}
            </span>
          </div>

          <div className="flex items-center gap-1 shrink-0">
            <button
              type="button"
              onClick={() => setModalOpen(true)}
              className="rounded-md px-2 py-1 text-[11.5px] font-medium text-[var(--waftmail-ink)] hover:bg-[var(--waftmail-wash-strong)] transition-colors press-scale cursor-default"
            >
              查看详情
            </button>
            {!analysis.aiReview && (
              <button
                type="button"
                disabled={aiLoading}
                onClick={() => void handleReanalyze(true)}
                className="inline-flex items-center gap-1 rounded-md px-2 py-1 text-[11.5px] font-medium text-[var(--waftmail-accent-text)] hover:bg-[var(--waftmail-accent-soft)] transition-colors press-scale cursor-default disabled:opacity-50"
              >
                <Sparkles className="w-3 h-3" />
                <span>{aiLoading ? "分析中…" : "AI 复核"}</span>
              </button>
            )}
            {!message.isSpam && !message.isDraft && <button
              type="button"
              disabled={moving}
              onClick={() => void handleSpam(true)}
              className="rounded-md px-2 py-1 text-[11.5px] font-medium text-[var(--waftmail-red)] hover:bg-[rgba(220,38,38,0.12)] transition-colors press-scale cursor-default"
            >
              这封移入垃圾
            </button>}
          </div>
        </div>
      )}
      {aiStatus && <span className="ml-2 text-xs text-[var(--waftmail-ink-3)]" role="status">{aiStatus}</span>}
      {message.isSpam && (
        <button type="button" disabled={moving} onClick={() => void handleSpam(false)}
          className="ml-2 text-xs underline text-[var(--waftmail-accent-text)]">
          这封移回收件箱
        </button>
      )}

      {/* Clean Centered macOS Security Inspector Sheet */}
      <AnimatePresence>
        {modalOpen && (
          <motion.div
            key="sec-modal-backdrop"
            data-ignore-keyboard
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={TRANSITION_FAST}
            onClick={() => setModalOpen(false)}
            className="fixed inset-0 z-[230] flex items-center justify-center bg-black/40 backdrop-blur-xs p-4"
          >
            <motion.div
              key="sec-modal-sheet"
              initial={{ opacity: 0, scale: 0.96, y: 8 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.97, y: 6 }}
              transition={SPRING_GENTLE}
              onClick={(e) => e.stopPropagation()}
              className="w-full max-w-[468px] rounded-2xl border border-[var(--waftmail-border-strong)] bg-[var(--waftmail-surface-elevated)] shadow-[var(--waftmail-modal-shadow)] overflow-hidden"
            >
              {/* Modal Header */}
              <div className="px-5 pt-4 pb-3.5 border-b border-[var(--waftmail-border-subtle)] flex items-start justify-between gap-3">
                <div className="space-y-1 min-w-0">
                  <div className="flex items-center gap-2">
                    {isDanger ? (
                      <ShieldAlert className="w-4 h-4 text-[var(--waftmail-red)] shrink-0" />
                    ) : isCaution ? (
                      <AlertTriangle className="w-4 h-4 text-[var(--waftmail-amber)] shrink-0" />
                    ) : (
                      <ShieldCheck className="w-4 h-4 text-[var(--waftmail-green)] shrink-0" />
                    )}
                    <span className="text-[14px] font-semibold text-[var(--waftmail-ink)]">
                      {isDanger
                        ? "高危钓鱼警报"
                        : isCaution
                        ? "发件来源需谨慎核实"
                        : "本封邮件未发现明显风险"}
                    </span>
                    <span
                      className={cn(
                        "rounded-full px-2 py-0.5 text-[10.5px] font-medium tabular-nums",
                        isDanger
                          ? "bg-[rgba(220,38,38,0.12)] text-[var(--waftmail-red)]"
                          : isCaution
                          ? "bg-[rgba(217,119,6,0.12)] text-[var(--waftmail-amber)]"
                          : "bg-[rgba(22,163,74,0.12)] text-[var(--waftmail-green)]"
                      )}
                    >
                      风险分 {analysis.score}/100
                    </span>
                  </div>
                  <p className="text-[12px] text-[var(--waftmail-ink-2)] leading-relaxed">
                    {analysis.summary}
                  </p>
                </div>

                <PressButton size="icon" onClick={() => setModalOpen(false)}>
                  <X className="w-4 h-4" />
                </PressButton>
              </div>

              {/* Body */}
              <div className="p-5 space-y-4">
                {/* Unified 4-cell Domain Health Segmented Strip */}
                <div className="space-y-1.5">
                  <div className="flex items-center justify-between text-[11px] text-[var(--waftmail-ink-3)]">
                    <span>
                      发件域名探测 · {analysis.domainHealth.domain || "未知"}
                    </span>
                    {analysis.domainHealth.punycode && (
                      <span
                        className={cn(
                          "font-mono text-[10.5px]",
                          hasHomoglyph
                            ? "text-[var(--waftmail-red)]"
                            : "text-[var(--waftmail-ink-3)]"
                        )}
                      >
                        {analysis.domainHealth.punycode}
                      </span>
                    )}
                  </div>
                  <div className="mb-3 space-y-1 text-xs text-[var(--waftmail-ink-2)]">
                    <p className={auth === "providerDmarcFail" ? "font-medium text-[var(--waftmail-amber)]" : "font-medium"}>{authLabel}</p>
                    <p>{auth === "providerDmarcPass" ? "已验证收件服务商的签名，该签名记录本封邮件通过 DMARC。"
                      : auth === "providerDmarcFail" ? "收件服务商签名记录为 DMARC 失败。转发可能影响认证，请独立核对敏感请求。"
                      : auth === "alignedDkimPass" ? "已在本机验证覆盖原邮件的 DKIM 签名，签名域与发件域一致。"
                      : auth === "unknown" ? "本封原件中暂无可核实的发件域认证结果。"
                      : "本封邮件尚无可信的 SPF、DKIM 或 DMARC 认证结果。"}</p>
                    {canVerify && <>
                      <p>从邮箱读取原件在本机验签，通过加密 DNS 查询签名公钥。</p>
                      <button type="button" disabled={auth === "pending"} onClick={() => void verifySender()}
                        className="font-medium text-[var(--waftmail-accent-text)] underline">
                        {auth === "pending" ? "正在核验…" : "核验这封邮件的发件域"}
                      </button>
                    </>}
                  </div>
                  <div className="grid grid-cols-3 divide-x divide-[var(--waftmail-border-subtle)] rounded-xl border border-[var(--waftmail-border)] bg-[var(--waftmail-list-bg)]">
                    {[
                      { label: "MX 记录", state: mxState },
                      { label: "SPF 域记录", state: spfState },
                      { label: "DMARC 策略", state: dmarcState },
                    ].map((cell) => (
                      <div key={cell.label} className="px-2.5 py-2 text-center">
                        <div className="text-[10.5px] text-[var(--waftmail-ink-3)]">
                          {cell.label}
                        </div>
                        <div
                          className={cn(
                            "text-[11.5px] font-medium mt-0.5",
                            cell.state.tone === "ok"
                              ? "text-[var(--waftmail-green)]"
                              : cell.state.tone === "bad"
                              ? "text-[var(--waftmail-red)]"
                              : "text-[var(--waftmail-ink-3)]"
                          )}
                        >
                          {cell.state.text}
                        </div>
                      </div>
                    ))}
                  </div>
                </div>

                {blockedTrackers > 0 && (
                  <div className="flex items-center justify-between gap-3 rounded-xl border border-[var(--waftmail-border)] bg-[var(--waftmail-list-bg)] px-3.5 py-2 text-[11.5px]">
                    <div className="flex items-center gap-1.5 text-[var(--waftmail-ink)] font-medium shrink-0">
                      <ShieldCheck className="w-3.5 h-3.5 text-[var(--waftmail-green)]" />
                      <span>隐私追踪拦截</span>
                    </div>
                    <div className="text-[var(--waftmail-ink-2)] truncate text-right">
                      {blockedLabel}
                      {trackerVendors.length > 0
                        ? `（${trackerVendors.join("、")}）`
                        : ""}
                    </div>
                  </div>
                )}

                {/* Flat Hairline-Divided Findings List */}
                <div className="max-h-[220px] overflow-y-auto waftmail-scroll rounded-xl border border-[var(--waftmail-border)] bg-[var(--waftmail-paper)] divide-y divide-[var(--waftmail-border-subtle)]">
                  {analysis.findings.map((item) => (
                    <div key={item.id} className="px-3.5 py-2.5 flex gap-2.5">
                      <span
                        className={cn(
                          "mt-1.5 w-1.5 h-1.5 rounded-full shrink-0",
                          item.severity === "danger"
                            ? "bg-[var(--waftmail-red)]"
                            : item.severity === "warn"
                            ? "bg-[var(--waftmail-amber)]"
                            : "bg-[var(--waftmail-green)]"
                        )}
                      />
                      <div className="min-w-0 flex-1">
                        <div className="text-[12px] font-medium text-[var(--waftmail-ink)]">
                          {item.title}
                        </div>
                        <div className="text-[11.5px] text-[var(--waftmail-ink-2)] mt-0.5 leading-relaxed waftmail-selectable">
                          {item.detail}
                        </div>
                      </div>
                    </div>
                  ))}
                </div>

                <div className="text-[11.5px] text-[var(--waftmail-ink-2)] bg-[var(--waftmail-wash)] rounded-lg px-3 py-2">
                  建议：{analysis.recommendation}
                </div>
                {analysis.aiReview && (
                  <div className="rounded-lg border border-[var(--waftmail-border-subtle)] px-3 py-2 text-xs">
                    <div className="mb-1 font-medium text-[var(--waftmail-ink)]">AI 辅助意见</div>
                    <p className="text-[var(--waftmail-ink-2)] waftmail-selectable">{analysis.aiReview.note}</p>
                  </div>
                )}
              </div>

              {/* Footer Actions */}
              <div className="px-5 py-3 border-t border-[var(--waftmail-border-subtle)] bg-[var(--waftmail-list-bg)] flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-1">
                  <PressButton
                    size="sm"
                    disabled={loading}
                    onClick={() => void handleReanalyze(false)}
                  >
                    <RefreshCw
                      className={cn("w-3 h-3", loading && "animate-spin")}
                    />
                    <span title="通过公共 DNS 解析器查询发件域名的 MX、SPF 和 DMARC 记录">查询域名记录</span>
                  </PressButton>

                  {!aiConfig?.enabled && (
                    <PressButton
                      size="sm"
                      onClick={() => {
                        setModalOpen(false);
                        setSettingsOpen(true, "ai");
                      }}
                    >
                      <Settings2 className="w-3 h-3" />
                      <span>配置 AI</span>
                    </PressButton>
                  )}
                </div>

                <div className="flex items-center gap-1.5">
                  <PressButton
                    size="sm"
                    variant="subtle"
                    disabled={aiLoading}
                    onClick={() => void handleReanalyze(true)}
                  >
                    <Sparkles className="w-3 h-3 text-[var(--waftmail-accent)]" />
                    <span>{aiLoading ? "AI 复核中…" : "AI 深度复核"}</span>
                  </PressButton>

                  {!isSafe && !message.isSpam && !message.isDraft && (
                    <PressButton
                      size="sm"
                      variant="danger"
                      disabled={moving}
                      onClick={() => void handleSpam(true)}
                    >
                      <Ban className="w-3 h-3" />
                      <span>将这封邮件移入垃圾邮件</span>
                    </PressButton>
                  )}
                </div>
              </div>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>
    </>
  );
}
