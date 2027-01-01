import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import {
  Calendar,
  Check,
  CircleAlert,
  Clock,
  Lock,
  Plus,
  RefreshCw,
  ShieldCheck,
  SquarePen,
  TriangleAlert,
  X,
} from "lucide-react";
import { ApiError, getApiErrorMessage } from "../lib/api";
import {
  activateFixedExpenseTemplate,
  confirmFixedExpenseReminder,
  createFixedExpenseTemplate,
  deactivateFixedExpenseTemplate,
  listActiveFinancialAccounts,
  listActiveFixedExpenseCategories,
  listFixedExpenseReminders,
  listFixedExpenseTemplates,
  updateFixedExpenseTemplate,
  type FinancialAccount,
  type FinancialCategory,
  type FixedExpenseFrequency,
  type FixedExpenseReminder,
  type FixedExpenseReminderListMeta,
  type FixedExpenseReminderStatus,
  type FixedExpenseTemplate,
  type UpdateFixedExpenseTemplateRequest,
} from "../lib/fixed-expenses";
import s from "../pages/BusinessPages.module.css";

type Props = {
  storeId?: string | null;
};

type ActiveTab = "reminders" | "templates";
type ReminderFilter = "all" | FixedExpenseReminderStatus;

const FREQUENCY_LABEL: Record<FixedExpenseFrequency, string> = {
  weekly: "Mingguan",
  monthly: "Bulanan",
  yearly: "Tahunan",
};

const rupiah = (value: number) =>
  new Intl.NumberFormat("id-ID", {
    style: "currency",
    currency: "IDR",
    maximumFractionDigits: 0,
  }).format(value);

const formatRupiahInput = (value: number | null) =>
  value === null ? "" : new Intl.NumberFormat("id-ID").format(value);

const pad = (n: number) => String(n).padStart(2, "0");

const todayIsoLocal = () => {
  const now = new Date();
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
};

// Format YYYY-MM-DD without shifting timezone via UTC parsing.
const formatCivilDate = (value: string) => {
  const parts = value.split("-").map(Number);
  if (parts.length !== 3 || parts.some((n) => !Number.isFinite(n))) return value;
  const [y, m, d] = parts;
  return new Intl.DateTimeFormat("id-ID", {
    day: "2-digit",
    month: "short",
    year: "numeric",
  }).format(new Date(y, m - 1, d));
};

function addCyclePreview(anchor: string, frequency: FixedExpenseFrequency): string {
  const parts = anchor.split("-").map(Number);
  if (parts.length !== 3 || parts.some((n) => !Number.isFinite(n))) return "";
  const [y, m, d] = parts;
  if (frequency === "weekly") {
    const next = new Date(y, m - 1, d + 7);
    return `${next.getFullYear()}-${pad(next.getMonth() + 1)}-${pad(next.getDate())}`;
  }
  const targetMonth = (m - 1) + (frequency === "yearly" ? 12 : 1);
  const lastDay = new Date(y, targetMonth + 1, 0).getDate();
  const next = new Date(y, targetMonth, Math.min(d, lastDay));
  return `${next.getFullYear()}-${pad(next.getMonth() + 1)}-${pad(next.getDate())}`;
}

function parsePositiveInteger(raw: string): number | null {
  const digits = raw.replace(/\D/g, "");
  if (!digits) return null;
  const parsed = Number.parseInt(digits, 10);
  return Number.isSafeInteger(parsed) && parsed > 0 ? parsed : null;
}

export default function FixedExpensesTracker({ storeId }: Props) {
  const activeStoreId = storeId?.trim() || null;

  const [activeTab, setActiveTab] = useState<ActiveTab>("reminders");
  const [reminderFilter, setReminderFilter] = useState<ReminderFilter>("all");

  const [templates, setTemplates] = useState<FixedExpenseTemplate[]>([]);
  const [reminders, setReminders] = useState<FixedExpenseReminder[]>([]);
  const [reminderMeta, setReminderMeta] = useState<FixedExpenseReminderListMeta | null>(null);
  const [categories, setCategories] = useState<FinancialCategory[]>([]);
  const [accounts, setAccounts] = useState<FinancialAccount[]>([]);

  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);

  // Two-step create template wizard state
  const [wizardOpen, setWizardOpen] = useState(false);
  const [initStep, setInitStep] = useState<1 | 2>(1);
  const [draftDate, setDraftDate] = useState(todayIsoLocal);
  const [frequency, setFrequency] = useState<FixedExpenseFrequency>("monthly");
  const [wizardExpenseName, setWizardExpenseName] = useState("");
  const [wizardEstimatedAmount, setWizardEstimatedAmount] = useState<number | null>(null);
  const [wizardCategoryId, setWizardCategoryId] = useState("");
  const [wizardErrors, setWizardErrors] = useState<{
    date?: string;
    frequency?: string;
    name?: string;
    amount?: string;
    category?: string;
  }>({});
  const [wizardSubmitError, setWizardSubmitError] = useState<string | null>(null);
  const [isSubmittingWizard, setIsSubmittingWizard] = useState(false);

  // Edit template dialog state
  const [editingTemplate, setEditingTemplate] = useState<FixedExpenseTemplate | null>(null);
  const [editName, setEditName] = useState("");
  const [editAmount, setEditAmount] = useState<number | null>(null);
  const [editCategoryId, setEditCategoryId] = useState("");
  const [editCycleStartDate, setEditCycleStartDate] = useState("");
  const [editFrequency, setEditFrequency] = useState<FixedExpenseFrequency>("monthly");
  const [editError, setEditError] = useState<string | null>(null);
  const [isSavingEdit, setIsSavingEdit] = useState(false);
  const [togglingTemplateId, setTogglingTemplateId] = useState<string | null>(null);

  // Confirm reminder dialog state
  const [confirmTarget, setConfirmTarget] = useState<FixedExpenseReminder | null>(null);
  const [confirmAmount, setConfirmAmount] = useState<number | null>(null);
  const [confirmDate, setConfirmDate] = useState("");
  const [confirmDescription, setConfirmDescription] = useState("");
  const [confirmAccountId, setConfirmAccountId] = useState("");
  const [confirmError, setConfirmError] = useState<string | null>(null);
  const [isConfirming, setIsConfirming] = useState(false);

  // Info dialog
  const [infoOpen, setInfoOpen] = useState(false);

  const dialogWizard = useRef<HTMLDialogElement>(null);
  const dialogEdit = useRef<HTMLDialogElement>(null);
  const dialogConfirm = useRef<HTMLDialogElement>(null);
  const dialogInfo = useRef<HTMLDialogElement>(null);

  // Stale-response guard across store switches and refreshes.
  const requestSeqRef = useRef(0);

  const categoryNameById = useMemo(() => {
    const map = new Map<string, string>();
    for (const cat of categories) map.set(cat.id, cat.name);
    return map;
  }, [categories]);

  const loadAll = useCallback(
    async (targetStoreId: string, statusFilter: ReminderFilter) => {
      const requestId = ++requestSeqRef.current;
      setLoading(true);
      setLoadError(null);
      try {
        const [templateRes, reminderRes, categoryRes, accountRes] = await Promise.all([
          listFixedExpenseTemplates(targetStoreId),
          listFixedExpenseReminders(
            targetStoreId,
            statusFilter === "all" ? undefined : statusFilter,
          ),
          listActiveFixedExpenseCategories(targetStoreId),
          listActiveFinancialAccounts(targetStoreId),
        ]);
        if (requestId !== requestSeqRef.current) return;

        setTemplates(templateRes.data);
        setReminders(reminderRes.data);
        setReminderMeta(reminderRes.meta);
        setCategories(categoryRes.data);
        setAccounts(accountRes.data);

        setWizardCategoryId((current) => {
          if (current && categoryRes.data.some((c) => c.id === current)) return current;
          const systemOther = categoryRes.data.find(
            (c) => c.isSystem && c.name === "Other",
          );
          return systemOther?.id ?? categoryRes.data[0]?.id ?? "";
        });
      } catch (error) {
        if (requestId !== requestSeqRef.current) return;
        setLoadError(getApiErrorMessage(error));
      } finally {
        if (requestId === requestSeqRef.current) {
          setLoading(false);
        }
      }
    },
    [],
  );

  // Reset all store-scoped state when active store changes.
  useEffect(() => {
    requestSeqRef.current += 1;
    setTemplates([]);
    setReminders([]);
    setReminderMeta(null);
    setCategories([]);
    setAccounts([]);
    setLoadError(null);
    setActionError(null);
    setActionSuccess(null);
    setWizardOpen(false);
    setEditingTemplate(null);
    setConfirmTarget(null);
    setWizardCategoryId("");
    setWizardErrors({});
    setWizardSubmitError(null);
    setConfirmError(null);
    setEditError(null);

    if (activeStoreId) {
      void loadAll(activeStoreId, reminderFilter);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeStoreId, loadAll]);

  // Reload reminders when status filter changes.
  const handleFilterChange = async (nextFilter: ReminderFilter) => {
    setReminderFilter(nextFilter);
    if (!activeStoreId) return;
    const requestId = ++requestSeqRef.current;
    setLoading(true);
    setLoadError(null);
    try {
      const reminderRes = await listFixedExpenseReminders(
        activeStoreId,
        nextFilter === "all" ? undefined : nextFilter,
      );
      if (requestId !== requestSeqRef.current) return;
      setReminders(reminderRes.data);
      setReminderMeta(reminderRes.meta);
    } catch (error) {
      if (requestId !== requestSeqRef.current) return;
      setLoadError(getApiErrorMessage(error));
    } finally {
      if (requestId === requestSeqRef.current) setLoading(false);
    }
  };

  // Sync native <dialog> elements with React state.
  useEffect(() => {
    const pairs: Array<[boolean, React.RefObject<HTMLDialogElement>]> = [
      [wizardOpen, dialogWizard],
      [editingTemplate !== null, dialogEdit],
      [confirmTarget !== null, dialogConfirm],
      [infoOpen, dialogInfo],
    ];
    for (const [open, ref] of pairs) {
      const dialog = ref.current;
      if (!dialog) continue;
      if (open && !dialog.open) dialog.showModal();
      if (!open && dialog.open) dialog.close();
    }
  }, [wizardOpen, editingTemplate, confirmTarget, infoOpen]);

  const openWizard = () => {
    setWizardErrors({});
    setWizardSubmitError(null);
    setActionError(null);
    setActionSuccess(null);
    setInitStep(1);
    setWizardOpen(true);
  };

  const resetWizardFields = () => {
    setInitStep(1);
    setDraftDate(reminderMeta?.today ?? todayIsoLocal());
    setFrequency("monthly");
    setWizardExpenseName("");
    setWizardEstimatedAmount(null);
    const systemOther = categories.find((c) => c.isSystem && c.name === "Other");
    setWizardCategoryId(systemOther?.id ?? categories[0]?.id ?? "");
    setWizardErrors({});
    setWizardSubmitError(null);
  };

  const validateStep1 = () => {
    const next: { date?: string; frequency?: string } = {};
    const maxDate = reminderMeta?.today ?? todayIsoLocal();
    if (!draftDate || !/^\d{4}-\d{2}-\d{2}$/.test(draftDate)) {
      next.date = "Tanggal mulai siklus wajib berformat YYYY-MM-DD.";
    } else if (draftDate > maxDate) {
      next.date = "Tanggal mulai siklus tidak boleh melebihi hari ini.";
    }
    if (!frequency) next.frequency = "Pilih frekuensi pencatatan.";
    setWizardErrors((current) => ({ ...current, date: next.date, frequency: next.frequency }));
    return Object.keys(next).length === 0;
  };

  const validateStep2 = () => {
    const next: { name?: string; amount?: string; category?: string } = {};
    if (!wizardExpenseName.trim()) {
      next.name = "Nama pengeluaran wajib diisi.";
    } else if (wizardExpenseName.trim().length > 120) {
      next.name = "Nama pengeluaran maksimal 120 karakter.";
    }
    if (
      wizardEstimatedAmount === null ||
      !Number.isInteger(wizardEstimatedAmount) ||
      wizardEstimatedAmount <= 0
    ) {
      next.amount = "Nominal perkiraan wajib berupa angka positif.";
    }
    if (!wizardCategoryId) {
      next.category =
        categories.length === 0
          ? "Kategori pengeluaran tetap belum tersedia dari backend."
          : "Pilih kategori pengeluaran tetap.";
    }
    setWizardErrors((current) => ({
      ...current,
      name: next.name,
      amount: next.amount,
      category: next.category,
    }));
    return Object.keys(next).length === 0;
  };

  const handleWizardSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (isSubmittingWizard) return;
    if (initStep === 1) {
      if (validateStep1()) {
        setWizardSubmitError(null);
        setInitStep(2);
      }
      return;
    }

    const step1Valid = validateStep1();
    const step2Valid = validateStep2();
    if (!step1Valid) {
      setInitStep(1);
      return;
    }
    if (!step2Valid || !activeStoreId || wizardEstimatedAmount === null) return;

    setIsSubmittingWizard(true);
    setWizardSubmitError(null);
    try {
      await createFixedExpenseTemplate(activeStoreId, {
        name: wizardExpenseName.trim(),
        estimatedAmount: wizardEstimatedAmount,
        expenseCategoryId: wizardCategoryId,
        cycleStartDate: draftDate,
        frequency,
      });
      setWizardOpen(false);
      resetWizardFields();
      setActionSuccess("Template pengeluaran tetap berhasil disimpan.");
      await loadAll(activeStoreId, reminderFilter);
    } catch (error) {
      if (error instanceof ApiError) {
        const fieldErrors: typeof wizardErrors = {};
        if (error.fields.cycleStartDate) fieldErrors.date = error.fields.cycleStartDate;
        if (error.fields.frequency) fieldErrors.frequency = error.fields.frequency;
        if (error.fields.name) fieldErrors.name = error.fields.name;
        if (error.fields.estimatedAmount) fieldErrors.amount = error.fields.estimatedAmount;
        if (error.fields.expenseCategoryId) fieldErrors.category = error.fields.expenseCategoryId;
        if (Object.keys(fieldErrors).length > 0) {
          setWizardErrors((current) => ({ ...current, ...fieldErrors }));
          if (fieldErrors.date || fieldErrors.frequency) setInitStep(1);
        }
      }
      setWizardSubmitError(getApiErrorMessage(error));
    } finally {
      setIsSubmittingWizard(false);
    }
  };

  const openEditTemplate = (template: FixedExpenseTemplate) => {
    setEditingTemplate(template);
    setEditName(template.name);
    setEditAmount(template.estimatedAmount);
    setEditCategoryId(template.expenseCategoryId);
    setEditCycleStartDate(template.cycleStartDate);
    setEditFrequency(template.frequency);
    setEditError(null);
  };

  const handleSaveEditTemplate = async (event: FormEvent) => {
    event.preventDefault();
    if (!activeStoreId || !editingTemplate || isSavingEdit) return;

    const trimmedName = editName.trim();
    if (!trimmedName || trimmedName.length > 120) {
      setEditError("Nama template harus 1–120 karakter.");
      return;
    }
    if (editAmount === null || !Number.isInteger(editAmount) || editAmount <= 0) {
      setEditError("Nominal perkiraan harus lebih dari 0.");
      return;
    }
    if (!editCategoryId) {
      setEditError("Pilih kategori pengeluaran tetap.");
      return;
    }
    if (!/^\d{4}-\d{2}-\d{2}$/.test(editCycleStartDate)) {
      setEditError("Tanggal mulai siklus harus berformat YYYY-MM-DD.");
      return;
    }

    const patch: UpdateFixedExpenseTemplateRequest = {};
    if (trimmedName !== editingTemplate.name) patch.name = trimmedName;
    if (editAmount !== editingTemplate.estimatedAmount) patch.estimatedAmount = editAmount;
    if (editCategoryId !== editingTemplate.expenseCategoryId) patch.expenseCategoryId = editCategoryId;
    if (editCycleStartDate !== editingTemplate.cycleStartDate) patch.cycleStartDate = editCycleStartDate;
    if (editFrequency !== editingTemplate.frequency) patch.frequency = editFrequency;

    if (Object.keys(patch).length === 0) {
      setEditingTemplate(null);
      return;
    }

    setIsSavingEdit(true);
    setEditError(null);
    try {
      await updateFixedExpenseTemplate(activeStoreId, editingTemplate.id, patch);
      setEditingTemplate(null);
      setActionSuccess("Template pengeluaran tetap berhasil diperbarui.");
      await loadAll(activeStoreId, reminderFilter);
    } catch (error) {
      setEditError(getApiErrorMessage(error));
    } finally {
      setIsSavingEdit(false);
    }
  };

  const handleToggleTemplate = async (template: FixedExpenseTemplate) => {
    if (!activeStoreId || togglingTemplateId) return;
    setTogglingTemplateId(template.id);
    setActionError(null);
    setActionSuccess(null);
    try {
      if (template.isActive) {
        await deactivateFixedExpenseTemplate(activeStoreId, template.id);
        setActionSuccess(`Template "${template.name}" dinonaktifkan. Reminder lama tetap tersimpan.`);
      } else {
        await activateFixedExpenseTemplate(activeStoreId, template.id);
        setActionSuccess(`Template "${template.name}" diaktifkan kembali.`);
      }
      await loadAll(activeStoreId, reminderFilter);
    } catch (error) {
      setActionError(getApiErrorMessage(error));
    } finally {
      setTogglingTemplateId(null);
    }
  };

  const openConfirmReminder = (reminder: FixedExpenseReminder) => {
    setConfirmTarget(reminder);
    setConfirmAmount(reminder.snapshotEstimatedAmount);
    setConfirmDate(reminderMeta?.today ?? todayIsoLocal());
    setConfirmDescription(`Pembayaran ${reminder.snapshotName}`);
    setConfirmAccountId(accounts[0]?.id ?? "");
    setConfirmError(null);
  };

  const handleConfirmReminder = async (event: FormEvent) => {
    event.preventDefault();
    if (!activeStoreId || !confirmTarget || isConfirming) return;

    if (confirmAmount === null || !Number.isInteger(confirmAmount) || confirmAmount <= 0) {
      setConfirmError("Nominal aktual harus lebih dari 0.");
      return;
    }
    if (!/^\d{4}-\d{2}-\d{2}$/.test(confirmDate)) {
      setConfirmError("Tanggal transaksi harus berformat YYYY-MM-DD.");
      return;
    }
    const trimmedDesc = confirmDescription.trim();
    if (!trimmedDesc || trimmedDesc.length > 2000) {
      setConfirmError("Deskripsi pembayaran wajib 1–2000 karakter.");
      return;
    }
    if (!confirmAccountId) {
      setConfirmError("Pilih akun keuangan aktif untuk pembayaran.");
      return;
    }

    setIsConfirming(true);
    setConfirmError(null);
    try {
      await confirmFixedExpenseReminder(activeStoreId, confirmTarget.id, {
        actualAmount: confirmAmount,
        transactionDate: confirmDate,
        description: trimmedDesc,
        accountId: confirmAccountId,
      });
      setConfirmTarget(null);
      setActionSuccess("Pembayaran berhasil dikonfirmasi dan dicatat sebagai transaksi.");
      await loadAll(activeStoreId, reminderFilter);
    } catch (error) {
      if (error instanceof ApiError && error.status === 409) {
        setConfirmError(getApiErrorMessage(error));
        await loadAll(activeStoreId, reminderFilter);
      } else {
        setConfirmError(getApiErrorMessage(error));
      }
    } finally {
      setIsConfirming(false);
    }
  };

  const nextDate = draftDate ? addCyclePreview(draftDate, frequency) : "";
  const pendingCount = reminders.filter((r) => r.status === "pending").length;
  const overdueCount = reminders.filter((r) => r.status === "overdue").length;
  const confirmedCount = reminders.filter((r) => r.status === "confirmed").length;

  // Missing store context: report honestly, never hard-code a store ID.
  if (!activeStoreId) {
    return (
      <article className={`${s.panel} ${s.fixedExpensesPanel}`}>
        <header className={s.fixedHeader}>
          <div>
            <h2>Pengeluaran Tetap</h2>
          </div>
        </header>
        <div className={s.fixedEmpty}>
          <span className={s.fixedEmptyIcon}>
            <CircleAlert size={30} aria-hidden="true" />
          </span>
          <strong>Konteks toko belum tersedia</strong>
          <p>
            Pilih toko aktif terlebih dahulu untuk memuat template, reminder,
            kategori, dan akun pembayaran pengeluaran tetap dari server.
          </p>
        </div>
      </article>
    );
  }

  return (
    <>
      <article className={`${s.panel} ${s.fixedExpensesPanel} ${s.feActivePanel}`}>
        <header className={s.fixedHeader}>
          <div>
            <h2>Pengeluaran Tetap</h2>
            <p>
              {overdueCount > 0 ? `${overdueCount} terlambat · ` : ""}
              {pendingCount} menunggu · {confirmedCount} lunas
            </p>
          </div>
          <button
            type="button"
            className={s.feAddItemPill}
            onClick={openWizard}
            disabled={loading}
          >
            <Plus size={14} aria-hidden="true" /> Tambah Template
          </button>
        </header>

        <div className={s.feTabRow} role="tablist" aria-label="Tampilan pengeluaran tetap">
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === "reminders"}
            className={`${s.feTabButton} ${activeTab === "reminders" ? s.feTabActive : ""}`}
            onClick={() => setActiveTab("reminders")}
          >
            Reminder ({reminders.length})
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === "templates"}
            className={`${s.feTabButton} ${activeTab === "templates" ? s.feTabActive : ""}`}
            onClick={() => setActiveTab("templates")}
          >
            Template ({templates.length})
          </button>
          <button
            type="button"
            className={s.feRefreshButton}
            onClick={() => void loadAll(activeStoreId, reminderFilter)}
            disabled={loading}
            aria-label="Muat ulang data pengeluaran tetap"
            title="Muat ulang"
          >
            <RefreshCw size={13} aria-hidden="true" />
          </button>
        </div>

        {actionError && (
          <div className={s.feBannerError} role="alert">
            <span>{actionError}</span>
            <button type="button" onClick={() => setActionError(null)} aria-label="Tutup pesan">
              <X size={14} />
            </button>
          </div>
        )}
        {actionSuccess && (
          <div className={s.feBannerSuccess} role="status">
            <span>{actionSuccess}</span>
            <button type="button" onClick={() => setActionSuccess(null)} aria-label="Tutup pesan">
              <X size={14} />
            </button>
          </div>
        )}

        {loadError && !loading && (
          <div className={s.fixedEmpty}>
            <span className={s.fixedEmptyIcon}>
              <TriangleAlert size={26} aria-hidden="true" />
            </span>
            <strong>Gagal memuat pengeluaran tetap</strong>
            <p>{loadError}</p>
            <button type="button" onClick={() => void loadAll(activeStoreId, reminderFilter)}>
              <RefreshCw size={14} aria-hidden="true" /> Coba lagi
            </button>
          </div>
        )}

        {loading && !loadError && (
          <div className={s.fixedEmpty}>
            <p>Memuat data pengeluaran tetap dari server...</p>
          </div>
        )}

        {!loading && !loadError && activeTab === "reminders" && (
          <>
            <div className={s.feFilterRow} role="group" aria-label="Filter status reminder">
              {(
                [
                  ["all", "Semua"],
                  ["pending", "Menunggu"],
                  ["overdue", "Terlambat"],
                  ["confirmed", "Lunas"],
                ] as const
              ).map(([value, label]) => (
                <button
                  key={value}
                  type="button"
                  aria-pressed={reminderFilter === value}
                  className={`${s.feFilterChip} ${reminderFilter === value ? s.feFilterChipActive : ""}`}
                  onClick={() => void handleFilterChange(value)}
                >
                  {label}
                </button>
              ))}
            </div>

            {reminders.length === 0 ? (
              <div className={s.fixedEmpty}>
                <span className={s.fixedEmptyIcon}>
                  <CircleAlert size={26} aria-hidden="true" />
                </span>
                <strong>
                  {templates.length === 0
                    ? "Belum ada template pengeluaran tetap"
                    : "Tidak ada reminder untuk filter ini"}
                </strong>
                <p>
                  {templates.length === 0
                    ? "Buat template pengeluaran tetap untuk mulai menerima reminder pembayaran."
                    : "Reminder dibuat otomatis oleh server mulai H-7 sebelum jatuh tempo."}
                </p>
                {templates.length === 0 && (
                  <button type="button" onClick={openWizard}>
                    <Plus size={14} aria-hidden="true" /> Buat Template Fixed Expenses
                  </button>
                )}
              </div>
            ) : (
              <div className={s.fixedPeriodList}>
                {reminders.map((reminder) => {
                  const isConfirmed = reminder.status === "confirmed";
                  const isOverdue = reminder.status === "overdue";
                  const categoryLabel =
                    categoryNameById.get(reminder.snapshotExpenseCategoryId) ??
                    "Kategori nonaktif";
                  return (
                    <article
                      key={reminder.id}
                      className={`${s.fixedItemCard} ${
                        isConfirmed ? s.fixedItemPaid : s.fixedItemUnpaid
                      }`}
                    >
                      <div className={s.fixedItemHeading}>
                        <strong>{reminder.snapshotName}</strong>
                        <span
                          className={`${s.fixedPeriodStatus} ${
                            isConfirmed
                              ? s.fixedStatusPaid
                              : isOverdue
                                ? s.feStatusOverdue
                                : s.fixedStatusUnpaid
                          }`}
                        >
                          {isConfirmed ? (
                            <Check size={12} aria-hidden="true" />
                          ) : isOverdue ? (
                            <TriangleAlert size={12} aria-hidden="true" />
                          ) : (
                            <Clock size={12} aria-hidden="true" />
                          )}{" "}
                          {isConfirmed
                            ? "Lunas"
                            : isOverdue
                              ? "Terlambat"
                              : "Menunggu"}
                        </span>
                        <strong
                          className={`${s.fixedItemAmount} ${
                            isConfirmed ? s.fixedAmountPaid : s.fixedAmountUnpaid
                          }`}
                        >
                          {rupiah(reminder.snapshotEstimatedAmount)}
                        </strong>
                      </div>
                      <small className={s.fixedCycleLine}>
                        <Calendar size={13} aria-hidden="true" /> Jatuh tempo:{" "}
                        <strong>{formatCivilDate(reminder.dueDate)}</strong> · {categoryLabel}
                      </small>
                      <div className={s.feItemActions}>
                        <small className={s.fixedItemHint}>
                          {isConfirmed && reminder.actualTransactionId
                            ? `Tercatat · ID ${reminder.actualTransactionId.slice(0, 8)}...`
                            : "Belum menjadi transaksi"}
                        </small>
                        {!isConfirmed && (
                          <button
                            type="button"
                            className={s.fixedPayButton}
                            onClick={() => openConfirmReminder(reminder)}
                          >
                            Bayar
                          </button>
                        )}
                      </div>
                    </article>
                  );
                })}
              </div>
            )}
          </>
        )}

        {!loading && !loadError && activeTab === "templates" && (
          templates.length === 0 ? (
            <div className={s.fixedEmpty}>
              <span className={s.fixedEmptyIcon}>
                <CircleAlert size={26} aria-hidden="true" />
              </span>
              <strong>Belum ada template pengeluaran tetap</strong>
              <p>Template menyimpan jadwal dan estimasi biaya tanpa mencatat transaksi kas.</p>
              <button type="button" onClick={openWizard}>
                <Plus size={14} aria-hidden="true" /> Buat Template Fixed Expenses
              </button>
            </div>
          ) : (
            <div className={s.fixedPeriodList}>
              {templates.map((template) => {
                const categoryLabel =
                  categoryNameById.get(template.expenseCategoryId) ?? "Kategori nonaktif";
                const isToggling = togglingTemplateId === template.id;
                return (
                  <article
                    key={template.id}
                    className={`${s.fixedItemCard} ${
                      template.isActive ? s.fixedItemPaid : s.feTemplateInactive
                    }`}
                  >
                    <div className={s.fixedItemHeading}>
                      <strong>{template.name}</strong>
                      <span className={s.feCyclePill}>
                        {FREQUENCY_LABEL[template.frequency]}
                      </span>
                      <strong className={s.fixedItemAmount}>
                        {rupiah(template.estimatedAmount)}
                      </strong>
                    </div>
                    <small className={s.fixedCycleLine}>
                      <Calendar size={13} aria-hidden="true" /> Mulai:{" "}
                      <strong>{formatCivilDate(template.cycleStartDate)}</strong> · {categoryLabel}
                    </small>
                    <div className={s.feItemActions}>
                      <small className={s.fixedItemHint}>
                        {template.isActive ? "Aktif" : "Nonaktif (reminder lama tetap ada)"}
                      </small>
                      <button
                        type="button"
                        onClick={() => openEditTemplate(template)}
                        disabled={isToggling}
                      >
                        <SquarePen size={13} aria-hidden="true" /> Edit
                      </button>
                      <button
                        type="button"
                        onClick={() => void handleToggleTemplate(template)}
                        disabled={isToggling}
                      >
                        {isToggling
                          ? "Memproses..."
                          : template.isActive
                            ? "Nonaktifkan"
                            : "Aktifkan"}
                      </button>
                    </div>
                  </article>
                );
              })}
            </div>
          )
        )}

        {reminderMeta && (
          <small className={s.feMetaFootnote}>
            Tanggal server: {formatCivilDate(reminderMeta.today)} ({reminderMeta.timezone})
          </small>
        )}
      </article>

      {/* Two-step wizard: Create Template */}
      <dialog
        ref={dialogWizard}
        className={`${s.fixedDialog} ${s.feScheduleDialog}`}
        onClose={() => setWizardOpen(false)}
      >
        <header>
          <div>
            <h2>{initStep === 1 ? "Inisialisasi Fixed Expenses" : "Data Pengeluaran Tetap"}</h2>
            <p>
              {initStep === 1
                ? "Atur jadwal siklus pencatatan pengeluaran tetap toko Anda."
                : "Masukkan pengeluaran tetap pertama untuk toko Anda."}
            </p>
          </div>
          <button
            className={s.dialogClose}
            aria-label="Tutup"
            type="button"
            onClick={() => setWizardOpen(false)}
          >
            <X size={19} />
          </button>
        </header>
        <div className={s.feWizardSteps} aria-label="Tahap inisialisasi">
          <div
            className={`${s.feWizardStep} ${
              initStep === 1 ? s.feWizardStepActive : s.feWizardStepDone
            }`}
          >
            <span>{initStep === 1 ? "1" : <Check size={12} aria-hidden="true" />}</span>
            <strong>Pengaturan Siklus</strong>
          </div>
          <span className={s.feWizardDivider} aria-hidden="true" />
          <div
            className={`${s.feWizardStep} ${initStep === 2 ? s.feWizardStepActive : ""}`}
          >
            <span>2</span>
            <strong>Data Pengeluaran</strong>
          </div>
        </div>
        <form onSubmit={(e) => void handleWizardSubmit(e)} noValidate>
          {initStep === 1 ? (
            <div className={s.feDialogBody}>
              <label className={s.fixedFormLabel}>
                Tanggal Mulai Siklus
                <div className={s.feDateRow}>
                  <input
                    type="date"
                    value={draftDate}
                    max={reminderMeta?.today ?? todayIsoLocal()}
                    onChange={(e) => {
                      setDraftDate(e.target.value);
                      setWizardErrors((current) => ({ ...current, date: undefined }));
                    }}
                    aria-invalid={Boolean(wizardErrors.date)}
                    required
                  />
                  <button
                    type="button"
                    className={s.dialogCancel}
                    onClick={() => {
                      setDraftDate(reminderMeta?.today ?? todayIsoLocal());
                      setWizardErrors((current) => ({ ...current, date: undefined }));
                    }}
                  >
                    Hari ini
                  </button>
                </div>
                {wizardErrors.date && (
                  <span className={s.feFieldError} role="alert">
                    {wizardErrors.date}
                  </span>
                )}
              </label>
              <fieldset className={s.feFrequency}>
                <legend>Siklus Pencatatan</legend>
                {(
                  [
                    ["weekly", "Mingguan", "tiap 7 hari"],
                    ["monthly", "Bulanan", "tiap 1 bulan"],
                    ["yearly", "Tahunan", "tiap 12 bulan"],
                  ] as const
                ).map(([value, title, note]) => (
                  <button
                    type="button"
                    aria-pressed={frequency === value}
                    className={frequency === value ? s.feFrequencySelected : ""}
                    onClick={() => {
                      setFrequency(value);
                      setWizardErrors((current) => ({ ...current, frequency: undefined }));
                    }}
                    key={value}
                  >
                    <strong>{title}</strong>
                    <span>{note}</span>
                    <i />
                  </button>
                ))}
              </fieldset>
              {wizardErrors.frequency && (
                <span className={s.feFieldError} role="alert">
                  {wizardErrors.frequency}
                </span>
              )}
              <div className={s.feNext}>
                <Clock size={17} aria-hidden="true" /> Siklus berikutnya:{" "}
                <strong>{nextDate && formatCivilDate(nextDate)}</strong>
              </div>
            </div>
          ) : (
            <div className={s.feDialogBody}>
              <label className={s.fixedFormLabel}>
                Nama Pengeluaran
                <input
                  type="text"
                  value={wizardExpenseName}
                  onChange={(e) => {
                    setWizardExpenseName(e.target.value);
                    setWizardSubmitError(null);
                    setWizardErrors((current) => ({ ...current, name: undefined }));
                  }}
                  placeholder="Contoh: Sewa Toko"
                  aria-invalid={Boolean(wizardErrors.name)}
                  required
                />
                {wizardErrors.name && (
                  <span className={s.feFieldError} role="alert">
                    {wizardErrors.name}
                  </span>
                )}
              </label>
              <label className={s.fixedFormLabel}>
                Nominal Perkiraan
                <div className={s.feAmountInput}>
                  <span>Rp</span>
                  <input
                    type="text"
                    inputMode="numeric"
                    value={formatRupiahInput(wizardEstimatedAmount)}
                    onChange={(e) => {
                      setWizardEstimatedAmount(parsePositiveInteger(e.target.value));
                      setWizardSubmitError(null);
                      setWizardErrors((current) => ({ ...current, amount: undefined }));
                    }}
                    placeholder="Contoh: 1.500.000"
                    aria-invalid={Boolean(wizardErrors.amount)}
                    required
                  />
                </div>
                {wizardErrors.amount && (
                  <span className={s.feFieldError} role="alert">
                    {wizardErrors.amount}
                  </span>
                )}
              </label>
              <label className={s.fixedFormLabel}>
                Kategori Pengeluaran
                <select
                  className={s.feWizardSelect}
                  value={wizardCategoryId}
                  onChange={(e) => {
                    setWizardCategoryId(e.target.value);
                    setWizardSubmitError(null);
                    setWizardErrors((current) => ({ ...current, category: undefined }));
                  }}
                  disabled={categories.length === 0}
                  aria-invalid={Boolean(wizardErrors.category)}
                  required
                >
                  {categories.length === 0 ? (
                    <option value="">Tidak ada kategori fixed aktif</option>
                  ) : (
                    categories.map((category) => (
                      <option key={category.id} value={category.id}>
                        {category.name}
                      </option>
                    ))
                  )}
                </select>
                {wizardErrors.category && (
                  <span className={s.feFieldError} role="alert">
                    {wizardErrors.category}
                  </span>
                )}
                {categories.length === 0 && (
                  <span className={s.feFieldHint}>
                    Kategori pengeluaran tetap belum tersedia untuk toko ini. Pastikan migrasi
                    FIN-08 sudah diterapkan.
                  </span>
                )}
              </label>
              {wizardSubmitError && (
                <div className={s.feBannerError} role="alert">
                  <span>{wizardSubmitError}</span>
                </div>
              )}
              <div className={s.feWizardNotice}>
                <CircleAlert size={16} aria-hidden="true" />
                <span>
                  Menyimpan template hanya mencatat jadwal. Transaksi pengeluaran dan arus kas
                  keluar dibuat saat reminder pembayaran dikonfirmasi.
                </span>
              </div>
            </div>
          )}
          <footer className={s.feDialogFooter}>
            {initStep === 1 ? (
              <>
                <button
                  type="button"
                  className={s.dialogCancel}
                  onClick={() => setWizardOpen(false)}
                >
                  Batal
                </button>
                <button type="submit" className={s.dialogConfirm}>
                  Selanjutnya
                </button>
              </>
            ) : (
              <>
                <button
                  type="button"
                  className={s.dialogCancel}
                  onClick={() => {
                    setWizardSubmitError(null);
                    setInitStep(1);
                  }}
                  disabled={isSubmittingWizard}
                >
                  Kembali
                </button>
                <button
                  type="submit"
                  className={s.dialogConfirm}
                  disabled={isSubmittingWizard || categories.length === 0}
                >
                  {isSubmittingWizard ? "Menyimpan..." : "Simpan Template"}
                </button>
              </>
            )}
          </footer>
        </form>
      </dialog>

      {/* Edit Template Dialog */}
      <dialog
        ref={dialogEdit}
        className={`${s.fixedDialog} ${s.feItemDialog}`}
        onClose={() => setEditingTemplate(null)}
      >
        <header>
          <div>
            <h2>Edit Template</h2>
            <p>Perubahan hanya memengaruhi reminder yang belum terbentuk.</p>
          </div>
          <button
            type="button"
            className={s.dialogClose}
            aria-label="Tutup"
            onClick={() => setEditingTemplate(null)}
          >
            <X size={19} />
          </button>
        </header>
        <form onSubmit={(e) => void handleSaveEditTemplate(e)} noValidate>
          <label className={s.fixedFormLabel}>
            Nama Pengeluaran
            <input
              type="text"
              value={editName}
              onChange={(e) => {
                setEditName(e.target.value);
                setEditError(null);
              }}
              required
            />
          </label>
          <label className={s.fixedFormLabel}>
            Nominal Perkiraan (Rp)
            <div className={s.feAmountInput}>
              <span>Rp</span>
              <input
                type="text"
                inputMode="numeric"
                value={formatRupiahInput(editAmount)}
                onChange={(e) => {
                  setEditAmount(parsePositiveInteger(e.target.value));
                  setEditError(null);
                }}
                required
              />
            </div>
          </label>
          <label className={s.fixedFormLabel}>
            Kategori Pengeluaran
            <select
              className={s.feWizardSelect}
              value={editCategoryId}
              onChange={(e) => {
                setEditCategoryId(e.target.value);
                setEditError(null);
              }}
              disabled={categories.length === 0}
              required
            >
              {categories.map((category) => (
                <option key={category.id} value={category.id}>
                  {category.name}
                </option>
              ))}
            </select>
          </label>
          <label className={s.fixedFormLabel}>
            Tanggal Mulai Siklus
            <input
              type="date"
              value={editCycleStartDate}
              onChange={(e) => {
                setEditCycleStartDate(e.target.value);
                setEditError(null);
              }}
              required
            />
          </label>
          <label className={s.fixedFormLabel}>
            Frekuensi
            <select
              className={s.feWizardSelect}
              value={editFrequency}
              onChange={(e) => setEditFrequency(e.target.value as FixedExpenseFrequency)}
            >
              <option value="weekly">Mingguan</option>
              <option value="monthly">Bulanan</option>
              <option value="yearly">Tahunan</option>
            </select>
          </label>
          {editError && (
            <div className={s.feBannerError} role="alert" style={{ margin: "0 26px" }}>
              <span>{editError}</span>
            </div>
          )}
          <footer>
            <button
              type="button"
              className={s.dialogCancel}
              onClick={() => setEditingTemplate(null)}
              disabled={isSavingEdit}
            >
              Batal
            </button>
            <button type="submit" className={s.dialogConfirm} disabled={isSavingEdit}>
              {isSavingEdit ? "Menyimpan..." : "Simpan Perubahan"}
            </button>
          </footer>
        </form>
      </dialog>

      {/* Confirm Payment Dialog */}
      <dialog
        ref={dialogConfirm}
        className={`${s.fixedDialog} ${s.feItemDialog}`}
        onClose={() => setConfirmTarget(null)}
      >
        <header>
          <div>
            <h2>Konfirmasi Pembayaran</h2>
            <p className={s.fePeriodContext}>{confirmTarget?.snapshotName}</p>
            <p>
              Jatuh tempo:{" "}
              {confirmTarget ? formatCivilDate(confirmTarget.dueDate) : "-"}
            </p>
          </div>
          <button
            type="button"
            className={s.dialogClose}
            aria-label="Tutup"
            onClick={() => setConfirmTarget(null)}
          >
            <X size={19} />
          </button>
        </header>
        <form onSubmit={(e) => void handleConfirmReminder(e)} noValidate>
          <label className={s.fixedFormLabel}>
            Nominal Aktual (Rp)
            <div className={s.feAmountInput}>
              <span>Rp</span>
              <input
                type="text"
                inputMode="numeric"
                value={formatRupiahInput(confirmAmount)}
                onChange={(e) => {
                  setConfirmAmount(parsePositiveInteger(e.target.value));
                  setConfirmError(null);
                }}
                required
              />
            </div>
          </label>
          <label className={s.fixedFormLabel}>
            Tanggal Transaksi
            <input
              type="date"
              value={confirmDate}
              onChange={(e) => {
                setConfirmDate(e.target.value);
                setConfirmError(null);
              }}
              required
            />
          </label>
          <label className={s.fixedFormLabel}>
            Akun Pembayaran
            <select
              className={s.feWizardSelect}
              value={confirmAccountId}
              onChange={(e) => {
                setConfirmAccountId(e.target.value);
                setConfirmError(null);
              }}
              disabled={accounts.length === 0}
              required
            >
              {accounts.length === 0 ? (
                <option value="">Tidak ada akun aktif</option>
              ) : (
                accounts.map((account) => (
                  <option key={account.id} value={account.id}>
                    {account.name} ({account.accountType})
                  </option>
                ))
              )}
            </select>
          </label>
          <label className={s.fixedFormLabel}>
            Deskripsi
            <input
              type="text"
              value={confirmDescription}
              onChange={(e) => {
                setConfirmDescription(e.target.value);
                setConfirmError(null);
              }}
              placeholder="Contoh: Pembayaran sewa bulan Januari"
              required
            />
          </label>
          {confirmError && (
            <div className={s.feBannerError} role="alert" style={{ margin: "0 26px" }}>
              <span>{confirmError}</span>
            </div>
          )}
          <footer>
            <button
              type="button"
              className={s.dialogCancel}
              onClick={() => setConfirmTarget(null)}
              disabled={isConfirming}
            >
              Batal
            </button>
            <button
              type="submit"
              className={s.dialogConfirm}
              disabled={isConfirming || accounts.length === 0}
            >
              {isConfirming ? "Memproses..." : "Konfirmasi Bayar"}
            </button>
          </footer>
        </form>
      </dialog>

      {/* Info Dialog */}
      <dialog
        ref={dialogInfo}
        className={`${s.fixedDialog} ${s.feInfoDialog}`}
        onClose={() => setInfoOpen(false)}
      >
        <header>
          <span>
            <CircleAlert size={21} aria-hidden="true" />
          </span>
          <div>
            <h2>Informasi Penting</h2>
            <p>Cara kerja Pengeluaran Tetap (Fixed Expenses)</p>
          </div>
        </header>
        <div className={s.feInfoList}>
          <section>
            <Calendar aria-hidden="true" />
            <div>
              <strong>Template bukan transaksi</strong>
              <p>Template hanya menyimpan jadwal pembayaran. Transaksi kas dibuat saat reminder dikonfirmasi.</p>
            </div>
          </section>
          <section>
            <Lock aria-hidden="true" />
            <div>
              <strong>Riwayat audit terjaga</strong>
              <p>Deaktivasi menghentikan reminder baru tanpa menghapus reminder historis.</p>
            </div>
          </section>
          <section>
            <ShieldCheck aria-hidden="true" />
            <div>
              <strong>Konfirmasi pembayaran eksplisit</strong>
              <p>Setiap konfirmasi mencatat nominal aktual, tanggal transaksi, deskripsi, dan akun pembayaran.</p>
            </div>
          </section>
        </div>
        <footer>
          <button
            type="button"
            className={s.dialogConfirm}
            onClick={() => setInfoOpen(false)}
          >
            Saya Mengerti
          </button>
        </footer>
      </dialog>
    </>
  );
}
