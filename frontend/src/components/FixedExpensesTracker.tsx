import { useCallback, useEffect, useRef, useState, type FormEvent, type RefObject } from "react";
import {
  Calendar,
  Check,
  ChevronDown,
  CircleAlert,
  Clock,
  Eye,
  Plus,
  SquarePen,
  TriangleAlert,
} from "lucide-react";
import s from "../pages/BusinessPages.module.css";

const INITIAL_ASSET = 4_630_000;
const INITIAL_OUTCOME = 7_820_000;

type ExpenseItem = {
  id: string;
  name: string;
  amount: number;
};

type PeriodExpenseItem = ExpenseItem & {
  overrideAmount?: number;
  paid: boolean;
};

type ExpensePeriod = {
  id: string;
  dueDate: string;
  label: string;
  items: PeriodExpenseItem[];
};

type TrackerState = {
  hasInitializedFE: boolean;
  initializedDate: string;
  startMonth: string;
  template: ExpenseItem[];
  periods: ExpensePeriod[];
  totalAsset: number;
  outcome: number;
};

type Props = {
  onBalancesChange: (balances: { totalAsset: number; outcome: number }) => void;
};

const emptyState: TrackerState = {
  hasInitializedFE: false,
  initializedDate: "",
  startMonth: "",
  template: [],
  periods: [],
  totalAsset: INITIAL_ASSET,
  outcome: INITIAL_OUTCOME,
};

const rupiah = (value: number) =>
  new Intl.NumberFormat("id-ID", {
    style: "currency",
    currency: "IDR",
    maximumFractionDigits: 0,
  }).format(value);

const pad = (value: number) => String(value).padStart(2, "0");

function localIsoDate(date: Date) {
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

function monthKey(value: string) {
  return value.slice(0, 7);
}

function formatMonth(value: string) {
  const [year, month] = value.slice(0, 7).split("-").map(Number);
  return new Intl.DateTimeFormat("id-ID", { month: "long", year: "numeric" }).format(new Date(year, month - 1, 1));
}

function formatDate(value: string) {
  const [year, month, day] = value.split("-").map(Number);
  const monthName = new Intl.DateTimeFormat("id-ID", { month: "short" }).format(new Date(year, month - 1, 1));
  return `${pad(day)} ${monthName} ${year}`;
}

function addMonthsClamped(anchorDate: string, offset: number) {
  const [year, month, day] = anchorDate.split("-").map(Number);
  const target = new Date(year, month - 1 + offset, 1);
  const targetYear = target.getFullYear();
  const targetMonth = target.getMonth();
  const lastDay = new Date(targetYear, targetMonth + 1, 0).getDate();
  return `${targetYear}-${pad(targetMonth + 1)}-${pad(Math.min(day, lastDay))}`;
}

function createPeriod(dueDate: string, label: string, template: ExpenseItem[]): ExpensePeriod {
  return {
    id: `period-${dueDate}`,
    dueDate,
    label,
    items: template.map((item) => ({ ...item, paid: false })),
  };
}

function periodsThroughCurrentMonth(state: TrackerState, today: Date): TrackerState {
  if (!state.hasInitializedFE || !state.initializedDate || state.periods.length === 0) return state;

  const periods = [...state.periods];
  const currentMonth = monthKey(localIsoDate(today));
  for (let index = 1; ; index += 1) {
    const dueDate = addMonthsClamped(state.initializedDate, index);
    if (monthKey(dueDate) > currentMonth) break;
    const id = `period-${dueDate}`;
    if (!periods.some((period) => period.id === id)) {
      periods.push(createPeriod(dueDate, formatMonth(dueDate), state.template));
    }
  }

  periods.sort((left, right) => left.dueDate.localeCompare(right.dueDate));
  return { ...state, periods };
}

export default function FixedExpensesTracker({ onBalancesChange }: Props) {
  const [state, setState] = useState<TrackerState>(() => ({ ...emptyState }));
  const [formOpen, setFormOpen] = useState(false);
  const [templateOpen, setTemplateOpen] = useState(false);
  const [infoOpen, setInfoOpen] = useState(false);
  const [warningOpen, setWarningOpen] = useState(false);
  const [verification, setVerification] = useState<{ periodId: string; itemId: string } | null>(null);
  const [override, setOverride] = useState<{ periodId: string; itemId: string; amount: string } | null>(null);
  const [expandedPeriod, setExpandedPeriod] = useState<string | null>(null);
  const [draftDate, setDraftDate] = useState("");
  const [draftMonth, setDraftMonth] = useState("");
  const [draftItems, setDraftItems] = useState<ExpenseItem[]>([]);

  const createDialog = useRef<HTMLDialogElement>(null);
  const templateDialog = useRef<HTMLDialogElement>(null);
  const infoDialog = useRef<HTMLDialogElement>(null);
  const warningDialog = useRef<HTMLDialogElement>(null);
  const verificationDialog = useRef<HTMLDialogElement>(null);
  const overrideDialog = useRef<HTMLDialogElement>(null);
  const observedPeriodCount = useRef(0);
  const pendingWarning = useRef(false);

  useEffect(() => {
    onBalancesChange({ totalAsset: state.totalAsset, outcome: state.outcome });
  }, [state, onBalancesChange]);

  useEffect(() => {
    const periodCount = state.periods.length;
    if (state.hasInitializedFE && periodCount > observedPeriodCount.current) {
      if (infoOpen) pendingWarning.current = true;
      else setWarningOpen(true);
    }
    observedPeriodCount.current = periodCount;
  }, [state.hasInitializedFE, state.periods.length, infoOpen]);

  useEffect(() => {
    if (!infoOpen && pendingWarning.current) {
      pendingWarning.current = false;
      setWarningOpen(true);
    }
  }, [infoOpen]);

  useEffect(() => {
    const dialogs: Array<[boolean, RefObject<HTMLDialogElement>, () => void]> = [
      [formOpen, createDialog, () => setFormOpen(false)],
      [templateOpen, templateDialog, () => setTemplateOpen(false)],
      [infoOpen, infoDialog, () => setInfoOpen(false)],
      [warningOpen, warningDialog, () => setWarningOpen(false)],
      [verification !== null, verificationDialog, () => setVerification(null)],
      [override !== null, overrideDialog, () => setOverride(null)],
    ];
    dialogs.forEach(([open, ref, close]) => {
      const dialog = ref.current;
      if (!dialog) return;
      if (open && !dialog.open) dialog.showModal();
      if (!open && dialog.open) dialog.close();
    });
  }, [formOpen, templateOpen, infoOpen, warningOpen, verification, override]);

  useEffect(() => {
    if (!state.hasInitializedFE) return;
    const updatePeriods = () => {
      setState((current) => {
        const updated = periodsThroughCurrentMonth(current, new Date());
        return updated.periods.length === current.periods.length ? current : updated;
      });
    };
    updatePeriods();

    const now = new Date();
    const nextMonth = new Date(now.getFullYear(), now.getMonth() + 1, 1);
    const timeout = window.setTimeout(updatePeriods, nextMonth.getTime() - now.getTime() + 1000);
    return () => window.clearTimeout(timeout);
  }, [state]);

  const openCreate = () => {
    const now = new Date();
    setDraftDate(localIsoDate(now));
    setDraftMonth(`${now.getFullYear()}-${pad(now.getMonth() + 1)}`);
    setDraftItems([{ id: `expense-${Date.now()}`, name: "", amount: 0 }]);
    setFormOpen(true);
  };

  const editDraftItem = (id: string, changes: Partial<ExpenseItem>) => {
    setDraftItems((items) => items.map((item) => item.id === id ? { ...item, ...changes } : item));
  };

  const normalizedItems = () => draftItems.map((item) => ({
    ...item,
    name: item.name.trim(),
    amount: Number(item.amount),
  }));

  const saveInitialization = (event: FormEvent) => {
    event.preventDefault();
    const items = normalizedItems();
    const today = localIsoDate(new Date());
    const currentMonth = monthKey(today);
    if (
      !draftDate
      || !draftMonth
      || draftDate > today
      || draftMonth > currentMonth
      || items.length === 0
      || items.some((item) => !item.name || !Number.isFinite(item.amount) || item.amount < 0)
    ) return;
    const initializedState: TrackerState = {
      hasInitializedFE: true,
      initializedDate: draftDate,
      startMonth: draftMonth,
      template: items,
      periods: [createPeriod(draftDate, formatMonth(draftMonth), items)],
      totalAsset: INITIAL_ASSET,
      outcome: INITIAL_OUTCOME,
    };
    const currentPeriods = periodsThroughCurrentMonth(initializedState, new Date());
    setState(currentPeriods);
    setExpandedPeriod(currentPeriods.periods[currentPeriods.periods.length - 1].id);
    setFormOpen(false);
    setInfoOpen(true);
  };

  const openTemplateEditor = () => {
    setDraftItems(state.template.map((item) => ({ ...item })));
    setTemplateOpen(true);
  };

  const saveTemplate = (event: FormEvent) => {
    event.preventDefault();
    const items = normalizedItems();
    if (items.length === 0 || items.some((item) => !item.name || !Number.isFinite(item.amount) || item.amount < 0)) return;
    setState((current) => ({ ...current, template: items }));
    setTemplateOpen(false);
  };

  const saveOverride = (event: FormEvent) => {
    event.preventDefault();
    if (!override) return;
    const amount = Number(override.amount);
    if (!Number.isFinite(amount) || amount < 0) return;
    setState((current) => ({
      ...current,
      periods: current.periods.map((period) => period.id === override.periodId ? {
        ...period,
        items: period.items.map((item) => item.id === override.itemId ? { ...item, overrideAmount: amount } : item),
      } : period),
    }));
    setOverride(null);
  };

  const paymentTarget = verification
    ? state.periods
        .map((period) => ({ period, item: period.items.find((candidate) => candidate.id === verification.itemId) }))
        .find((entry) => entry.period.id === verification.periodId)
    : undefined;

  const confirmPayment = () => {
    if (!verification || !paymentTarget?.item || paymentTarget.item.paid) {
      setVerification(null);
      return;
    }
    const amount = paymentTarget.item.overrideAmount ?? paymentTarget.item.amount;
    setState((current) => ({
      ...current,
      totalAsset: current.totalAsset - amount,
      outcome: current.outcome + amount,
      periods: current.periods.map((period) => period.id === verification.periodId ? {
        ...period,
        items: period.items.map((item) => item.id === verification.itemId ? { ...item, paid: true } : item),
      } : period),
    }));
    setVerification(null);
  };

  const today = localIsoDate(new Date());
  const currentMonth = monthKey(today);
  const overduePeriods = state.periods
    .filter((period) => monthKey(period.dueDate) <= currentMonth)
    .map((period) => ({
      period,
      unpaid: period.items.filter((item) => !item.paid),
      total: period.items.reduce((sum, item) => sum + (item.paid ? 0 : item.overrideAmount ?? item.amount), 0),
    }))
    .filter(({ unpaid }) => unpaid.length > 0);
  const unpaidCount = overduePeriods.reduce((total, entry) => total + entry.unpaid.length, 0);
  const currentPeriod = state.periods[state.periods.length - 1];
  const currentPeriodTotal = currentPeriod?.items.reduce((sum, item) => sum + (item.overrideAmount ?? item.amount), 0) ?? 0;
  const currentPeriodPaidAmount = currentPeriod?.items.reduce(
    (sum, item) => sum + (item.paid ? item.overrideAmount ?? item.amount : 0),
    0,
  ) ?? 0;
  const currentPeriodPaidCount = currentPeriod?.items.filter((item) => item.paid).length ?? 0;

  const itemFormFields = (prefix: string) => (
    <div className={s.fixedTemplateEditor}>
      {draftItems.map((item, index) => (
        <div className={s.fixedTemplateRow} key={item.id}>
          <input
            aria-label={`${prefix} nama item ${index + 1}`}
            placeholder="Nama pengeluaran"
            value={item.name}
            onChange={(event) => editDraftItem(item.id, { name: event.target.value })}
            required
          />
          <input
            aria-label={`${prefix} nominal item ${index + 1}`}
            type="number"
            min="0"
            step="1000"
            placeholder="Nominal"
            value={item.amount}
            onChange={(event) => editDraftItem(item.id, { amount: Number(event.target.value) })}
            required
          />
        </div>
      ))}
    </div>
  );

  const addDraftItem = () => {
    setDraftItems((items) => [...items, { id: `expense-${Date.now()}-${items.length}`, name: "", amount: 0 }]);
  };

  if (!state.hasInitializedFE) {
    return (
      <>
        <article className={`${s.panel} ${s.fixedExpensesPanel}`}>
          <header className={s.fixedHeader}>
            <div>
              <h2>Pengeluaran Tetap</h2>
            </div>
          </header>
          <div className={s.fixedEmpty}>
            <span className={s.fixedEmptyIcon}><CircleAlert size={30} aria-hidden="true" /></span>
            <strong>Template Fixed Expenses belum diinisialisasi</strong>
            <p>Buat template pengeluaran tetap untuk mulai membuat periode pembayaran.</p>
            <button type="button" onClick={openCreate}><Plus size={14} /> Buat Template</button>
          </div>
        </article>
        <dialog ref={createDialog} className={s.fixedDialog} onClose={() => setFormOpen(false)}>
          <button type="button" className={s.dialogClose} aria-label="Tutup" onClick={() => setFormOpen(false)}>×</button>
          <h2>Inisialisasi Fixed Expenses</h2>
          <form onSubmit={saveInitialization}>
            <div className={s.fixedDateFields}>
              <label>Tanggal inisialisasi<input type="date" max={today} value={draftDate} onChange={(event) => setDraftDate(event.target.value)} required /></label>
              <label>Bulan/tahun awal<input type="month" max={currentMonth} value={draftMonth} onChange={(event) => setDraftMonth(event.target.value)} required /></label>
            </div>
            {itemFormFields("Template")}
            <button type="button" className={s.fixedAddItem} onClick={addDraftItem}><Plus size={13} /> Tambah item</button>
            <button type="submit" className={s.dialogConfirm}>Simpan Inisialisasi</button>
          </form>
        </dialog>
        <dialog ref={infoDialog} className={s.fixedDialog} onClose={() => setInfoOpen(false)}>
          <button type="button" className={s.dialogClose} aria-label="Tutup" onClick={() => setInfoOpen(false)}>×</button>
          <h2>Informasi Penting</h2>
          <ul className={s.fixedInfoList}>
            <li>Siklus bulanan berikutnya mengikuti tanggal inisialisasi. Tanggal 29–31 disesuaikan ke hari terakhir bulan, lalu kembali ke tanggal jangkar bila tersedia.</li>
            <li>Item Fixed Expenses tidak dapat dihapus dari template maupun periode.</li>
            <li>Edit nominal pada periode tertentu hanya memengaruhi periode itu. Edit Template berlaku untuk periode baru ke depan.</li>
            <li>Pembayaran menggunakan verifikasi 2 langkah, langsung memotong Total Aset dan menambah Outcome.</li>
          </ul>
          <button type="button" className={s.dialogConfirm} onClick={() => setInfoOpen(false)}>Mengerti</button>
        </dialog>
      </>
    );
  }

  return (
    <>
      <article className={`${s.panel} ${s.fixedExpensesPanel}`}>
        <header className={s.fixedHeader}>
          <div>
            <h2>Pengeluaran Tetap</h2>
            <p>
              {currentPeriodPaidCount}/{currentPeriod?.items.length ?? 0} lunas · {rupiah(currentPeriodPaidAmount)} / {rupiah(currentPeriodTotal)}
            </p>
          </div>
          <button type="button" className={s.fixedEditTemplate} onClick={openTemplateEditor}>
            <Eye size={14} /> Inisialisasi / Edit Template
          </button>
        </header>
        <div className={s.fixedPeriodList}>
          {state.periods.map((period, periodIndex) => {
            const allPaid = period.items.every((item) => item.paid);
            const isExpanded = expandedPeriod === period.id;
            const total = period.items.reduce((sum, item) => sum + (item.overrideAmount ?? item.amount), 0);
            const paidCount = period.items.filter((item) => item.paid).length;
            const paidAmount = period.items.reduce(
              (sum, item) => sum + (item.paid ? item.overrideAmount ?? item.amount : 0),
              0,
            );
            const remaining = total - paidAmount;
            const cycleStart = periodIndex === 0
              ? addMonthsClamped(state.initializedDate, -1)
              : state.periods[periodIndex - 1].dueDate;
            return (
              <article key={period.id} className={`${s.fixedPeriodCard} ${allPaid ? s.fixedPeriodPaid : s.fixedPeriodUnpaid}`}>
                <button
                  type="button"
                  className={s.fixedPeriodSummary}
                  aria-expanded={isExpanded}
                  onClick={() => setExpandedPeriod(isExpanded ? null : period.id)}
                >
                  <span className={s.fixedPeriodTop}>
                    <span className={s.fixedPeriodTitle}>
                      <strong>{period.label}</strong>
                      <span className={`${s.fixedPeriodStatus} ${allPaid ? s.fixedStatusPaid : s.fixedStatusUnpaid}`}>
                        {allPaid ? <Check size={13} /> : <TriangleAlert size={13} />}
                        {allPaid ? "Lunas" : "Belum bayar"}
                      </span>
                    </span>
                    <ChevronDown size={16} className={isExpanded ? s.fixedChevronOpen : ""} />
                  </span>
                  <span className={s.fixedPeriodProgress}>
                    {paidCount}/{period.items.length} lunas · Total {rupiah(total)} · <span>Sisa {rupiah(remaining)}</span>
                  </span>
                </button>
                {isExpanded && (
                  <>
                    <div className={s.fixedCycleLine}>
                      <Calendar size={14} />
                      <span>Siklus: <strong>{formatDate(cycleStart)} – {formatDate(period.dueDate)}</strong></span>
                    </div>
                    <div className={s.fixedPeriodItems}>
                      {period.items.map((item) => (
                        <article className={`${s.fixedItemCard} ${item.paid ? s.fixedItemPaid : s.fixedItemUnpaid}`} key={item.id}>
                          <div className={s.fixedItemContent}>
                            <div className={s.fixedItemHeading}>
                              <strong>{item.name}</strong>
                              {item.overrideAmount !== undefined && <span className={s.fixedAdjustedBadge}>Disesuaikan</span>}
                              <Eye size={12} className={s.fixedInspectIcon} aria-label="Info pengeluaran" />
                            </div>
                            <strong className={`${s.fixedItemAmount} ${item.paid ? s.fixedAmountPaid : s.fixedAmountUnpaid}`}>
                              {rupiah(item.overrideAmount ?? item.amount)}
                            </strong>
                            <small className={s.fixedItemHint}>
                              {item.paid
                                ? <><Check size={13} /> Sudah dibayar (tercatat di saldo)</>
                                : <><Clock size={13} /> Klik “Bayar” untuk verifikasi 2 langkah</>}
                            </small>
                          </div>
                          <div className={s.fixedItemActions}>
                            <button type="button" onClick={() => setOverride({
                              periodId: period.id,
                              itemId: item.id,
                              amount: String(item.overrideAmount ?? item.amount),
                            })} disabled={item.paid}><SquarePen size={12} /> Edit</button>
                            {item.paid
                              ? <span className={s.fixedPaidBadge}><Check size={13} /> Lunas</span>
                              : <button type="button" className={s.fixedPayButton} onClick={() => setVerification({ periodId: period.id, itemId: item.id })}>Bayar</button>}
                          </div>
                        </article>
                      ))}
                    </div>
                  </>
                )}
              </article>
            );
          })}
        </div>
      </article>

      <dialog ref={templateDialog} className={s.fixedDialog} onClose={() => setTemplateOpen(false)}>
        <button type="button" className={s.dialogClose} aria-label="Tutup" onClick={() => setTemplateOpen(false)}>×</button>
        <h2>Edit Template</h2>
        <p className={s.fixedDialogNote}>Perubahan diterapkan untuk periode baru. Periode yang sudah ada tetap menjadi snapshot.</p>
        <form onSubmit={saveTemplate}>
          {itemFormFields("Template")}
          <button type="button" className={s.fixedAddItem} onClick={addDraftItem}><Plus size={13} /> Tambah item</button>
          <button type="submit" className={s.dialogConfirm}>Simpan Template</button>
        </form>
      </dialog>

      <dialog ref={overrideDialog} className={s.fixedDialog} onClose={() => setOverride(null)}>
        <button type="button" className={s.dialogClose} aria-label="Tutup" onClick={() => setOverride(null)}>×</button>
        <h2>Edit Nominal Periode</h2>
        <form onSubmit={saveOverride}>
          <label className={s.fixedFormLabel}>Nominal baru
            <input type="number" min="0" step="1000" value={override?.amount ?? ""} onChange={(event) => setOverride((current) => current ? { ...current, amount: event.target.value } : current)} required />
          </label>
          <p className={s.fixedDialogNote}>Perubahan ini hanya memengaruhi periode yang dipilih.</p>
          <button type="submit" className={s.dialogConfirm}>Simpan Perubahan</button>
        </form>
      </dialog>

      <dialog ref={verificationDialog} className={s.fixedDialog} onClose={() => setVerification(null)}>
        <button type="button" className={s.dialogClose} aria-label="Tutup" onClick={() => setVerification(null)}>×</button>
        <h2>Verifikasi Pembayaran</h2>
        {paymentTarget?.item && (
          <>
            <p>Pembayaran sebesar <strong>{rupiah(paymentTarget.item.overrideAmount ?? paymentTarget.item.amount)}</strong> akan dipotong dari Total Aset dan ditambahkan ke Outcome.</p>
            <p className={s.fixedDialogNote}>Transaksi tetap dicatat meskipun periode ini sudah lewat.</p>
            <div className={s.fixedDialogActions}>
              <button type="button" className={s.dialogCancel} onClick={() => setVerification(null)}>Cek ulang</button>
              <button type="button" className={s.dialogConfirm} onClick={confirmPayment}>Setuju</button>
            </div>
          </>
        )}
      </dialog>

      <dialog ref={warningDialog} className={`${s.fixedDialog} ${s.fixedWarningDialog}`} onClose={() => setWarningOpen(false)}>
        <button type="button" className={s.dialogClose} aria-label="Tutup" onClick={() => setWarningOpen(false)}>×</button>
        <h2>Perhatian, terdapat {unpaidCount} pengeluaran yang belum diverifikasi</h2>
        <div className={s.fixedWarningDetails}>
          {overduePeriods.map(({ period, total }) => (
            <p key={period.id}><Calendar size={14} /><strong>{period.label}</strong><span>{rupiah(total)}</span></p>
          ))}
        </div>
        <button type="button" className={s.dialogConfirm} onClick={() => setWarningOpen(false)}>Tutup</button>
      </dialog>

      <dialog ref={infoDialog} className={s.fixedDialog} onClose={() => setInfoOpen(false)}>
        <button type="button" className={s.dialogClose} aria-label="Tutup" onClick={() => setInfoOpen(false)}>×</button>
        <h2>Informasi Penting</h2>
        <ul className={s.fixedInfoList}>
          <li>Siklus bulanan berikutnya mengikuti tanggal inisialisasi. Tanggal 29–31 disesuaikan ke hari terakhir bulan, lalu kembali ke tanggal jangkar bila tersedia.</li>
          <li>Item Fixed Expenses tidak dapat dihapus dari template maupun periode.</li>
          <li>Edit nominal pada periode tertentu hanya memengaruhi periode itu. Edit Template berlaku untuk periode baru ke depan.</li>
          <li>Pembayaran menggunakan verifikasi 2 langkah, langsung memotong Total Aset dan menambah Outcome.</li>
        </ul>
        <button type="button" className={s.dialogConfirm} onClick={() => setInfoOpen(false)}>Mengerti</button>
      </dialog>
    </>
  );
}
