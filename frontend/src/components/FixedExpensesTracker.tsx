import { useEffect, useRef, useState, type FormEvent, type RefObject } from "react";
import { Calendar, Check, ChevronDown, CircleAlert, Clock, Eye, Lock, SquarePen, Plus, ShieldCheck, TriangleAlert, X } from "lucide-react";
import s from "../pages/BusinessPages.module.css";

const INITIAL_ASSET = 4_630_000;
const INITIAL_OUTCOME = 7_820_000;
type Frequency = "weekly" | "monthly" | "yearly";
type ExpenseItem = { id: string; name: string; amount: number; paid: boolean };
type ExpensePeriod = { id: string; dueDate: string; label: string; items: ExpenseItem[] };
type TrackerState = { initializedDate: string; frequency: Frequency; periods: ExpensePeriod[]; totalAsset: number; outcome: number };
type Props = { onBalancesChange: (balances: { totalAsset: number; outcome: number }) => void };
const rupiah = (value: number) => new Intl.NumberFormat("id-ID", { style: "currency", currency: "IDR", maximumFractionDigits: 0 }).format(value);
const pad = (n: number) => String(n).padStart(2, "0");
const iso = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const parseDate = (value: string) => { const [y, m, d] = value.split("-").map(Number); return new Date(y, m - 1, d); };
const formatDate = (value: string) => new Intl.DateTimeFormat("id-ID", { day: "2-digit", month: "short", year: "numeric" }).format(parseDate(value));
const formatPeriod = (value: string, frequency: Frequency) => frequency === "weekly"
  ? `Minggu ke-${Math.ceil(parseDate(value).getDate() / 7)} · ${new Intl.DateTimeFormat("id-ID", { month: "long", year: "numeric" }).format(parseDate(value))}`
  : new Intl.DateTimeFormat("id-ID", { month: frequency === "monthly" ? "long" : undefined, year: "numeric" }).format(parseDate(value));
function addCycle(anchor: string, frequency: Frequency, count: number) {
  const date = parseDate(anchor);
  if (frequency === "weekly") date.setDate(date.getDate() + count * 7);
  else {
    const targetMonth = date.getMonth() + count * (frequency === "yearly" ? 12 : 1);
    const lastDay = new Date(date.getFullYear(), targetMonth + 1, 0).getDate();
    return iso(new Date(date.getFullYear(), targetMonth, Math.min(date.getDate(), lastDay)));
  }
  return iso(date);
}
const makePeriod = (dueDate: string, frequency: Frequency): ExpensePeriod => ({ id: `period-${dueDate}`, dueDate, label: formatPeriod(dueDate, frequency), items: [] });

export default function FixedExpensesTracker({ onBalancesChange }: Props) {
  const [state, setState] = useState<TrackerState | null>(null);
  const [initOpen, setInitOpen] = useState(false);
  const [infoOpen, setInfoOpen] = useState(false);
  const [addOpen, setAddOpen] = useState(false);
  const [warningOpen, setWarningOpen] = useState(false);
  const [verification, setVerification] = useState<{ periodId: string; itemId: string } | null>(null);
  const [editing, setEditing] = useState<{ periodId: string; item: ExpenseItem } | null>(null);
  const [draftDate, setDraftDate] = useState(iso(new Date()));
  const [frequency, setFrequency] = useState<Frequency>("monthly");
  const [activePeriodId, setActivePeriodId] = useState("");
  const [itemName, setItemName] = useState("");
  const [itemAmount, setItemAmount] = useState("");
  const dialogInit = useRef<HTMLDialogElement>(null), dialogInfo = useRef<HTMLDialogElement>(null), dialogAdd = useRef<HTMLDialogElement>(null), dialogWarning = useRef<HTMLDialogElement>(null), dialogVerify = useRef<HTMLDialogElement>(null), dialogEdit = useRef<HTMLDialogElement>(null);
  useEffect(() => { onBalancesChange(state ? { totalAsset: state.totalAsset, outcome: state.outcome } : { totalAsset: INITIAL_ASSET, outcome: INITIAL_OUTCOME }); }, [state, onBalancesChange]);
  useEffect(() => {
    const pairs: Array<[boolean, RefObject<HTMLDialogElement>, () => void]> = [
      [initOpen, dialogInit, () => setInitOpen(false)], [infoOpen, dialogInfo, () => setInfoOpen(false)], [addOpen, dialogAdd, () => setAddOpen(false)], [warningOpen, dialogWarning, () => setWarningOpen(false)], [verification !== null, dialogVerify, () => setVerification(null)], [editing !== null, dialogEdit, () => setEditing(null)],
    ];
    pairs.forEach(([open, ref, close]) => { const dialog = ref.current; if (!dialog) return; if (open && !dialog.open) dialog.showModal(); if (!open && dialog.open) dialog.close(); });
  }, [initOpen, infoOpen, addOpen, warningOpen, verification, editing]);
  useEffect(() => {
    if (!state) return;
    const tick = () => setState(current => {
      if (!current) return current;
      const periods = [...current.periods];
      for (let i = 1; ; i++) { const due = addCycle(current.initializedDate, current.frequency, i); if (due > iso(new Date())) break; if (!periods.some(p => p.dueDate === due)) periods.push(makePeriod(due, current.frequency)); }
      return periods.length === current.periods.length ? current : { ...current, periods };
    });
    tick();
    const timer = window.setInterval(tick, 60_000);
    return () => window.clearInterval(timer);
  }, [state?.initializedDate, state?.frequency]);
  const saveInitialization = (event: FormEvent) => {
    event.preventDefault();
    if (!draftDate) return;
    const now = iso(new Date());
    if (draftDate > now) return;
    const periods = [makePeriod(draftDate, frequency)];
    for (let i = 1; ; i++) { const due = addCycle(draftDate, frequency, i); if (due > now) break; periods.push(makePeriod(due, frequency)); }
    setState({ initializedDate: draftDate, frequency, periods, totalAsset: INITIAL_ASSET, outcome: INITIAL_OUTCOME });
    setActivePeriodId(periods[periods.length - 1]?.id ?? ""); setInitOpen(false); setInfoOpen(true);
  };
  const openAdd = (periodId: string) => { setActivePeriodId(periodId); setItemName(""); setItemAmount(""); setAddOpen(true); };
  const saveItem = (event: FormEvent) => {
    event.preventDefault(); const amount = Number(itemAmount); if (!state || !itemName.trim() || !Number.isFinite(amount) || amount <= 0) return;
    const item: ExpenseItem = { id: `expense-${Date.now()}`, name: itemName.trim(), amount, paid: false };
    setState(current => current ? { ...current, periods: current.periods.map(p => p.id === activePeriodId ? { ...p, items: [...p.items, item] } : p) } : current); setAddOpen(false);
  };
  const saveEdit = (event: FormEvent) => { event.preventDefault(); if (!state || !editing || !editing.item.name.trim() || editing.item.amount <= 0) return; setState(current => current ? { ...current, periods: current.periods.map(p => p.id === editing.periodId ? { ...p, items: p.items.map(i => i.id === editing.item.id ? editing.item : i) } : p) } : current); setEditing(null); };
  const target = state && verification ? state.periods.find(p => p.id === verification.periodId)?.items.find(i => i.id === verification.itemId) : undefined;
  const confirmPayment = () => { if (!state || !verification || !target || target.paid) return setVerification(null); setState(current => current ? { ...current, totalAsset: current.totalAsset - target.amount, outcome: current.outcome + target.amount, periods: current.periods.map(p => p.id === verification.periodId ? { ...p, items: p.items.map(i => i.id === target.id ? { ...i, paid: true } : i) } : p) } : current); setVerification(null); };
  const currentPeriod = state?.periods[state.periods.length - 1];
  const unpaid = state?.periods.flatMap(p => p.items.filter(i => !i.paid).map(item => ({ period: p, item }))) ?? [];
  const nextDate = draftDate ? addCycle(draftDate, frequency, 1) : "";

  if (!state) return <>
    <article className={`${s.panel} ${s.fixedExpensesPanel}`}>
      <header className={s.fixedHeader}><div><h2>Pengeluaran Tetap</h2></div></header>
      <div className={s.fixedEmpty}><span className={s.fixedEmptyIcon}><CircleAlert size={30} aria-hidden="true" /></span><strong>Template Fixed Expenses belum diinisialisasi</strong><p>Buat template pengeluaran tetap untuk mulai membuat periode pembayaran.</p><button type="button" onClick={() => { setDraftDate(iso(new Date())); setInitOpen(true); }}><Plus size={14} /> Buat Template Fixed Expenses</button></div>
    </article>
    <dialog ref={dialogInit} className={`${s.fixedDialog} ${s.feScheduleDialog}`} onClose={() => setInitOpen(false)}>
      <header><div><h2>Inisialisasi Fixed Expenses</h2><p>Atur jadwal siklus pencatatan pengeluaran tetap toko Anda.</p></div><button className={s.dialogClose} aria-label="Tutup" type="button" onClick={() => setInitOpen(false)}><X size={19}/></button></header>
      <form onSubmit={saveInitialization}><div className={s.feDialogBody}><label className={s.fixedFormLabel}>Tanggal Inisialisasi<div className={s.feDateRow}><input type="date" value={draftDate} max={iso(new Date())} onChange={e => setDraftDate(e.target.value)} required/><button type="button" className={s.dialogCancel} onClick={() => setDraftDate(iso(new Date()))}>Hari ini</button></div></label>
        <fieldset className={s.feFrequency}><legend>Siklus Pencatatan</legend>{([ ["weekly", "Mingguan", "tiap 7 hari"], ["monthly", "Bulanan", "tiap 1 bulan"], ["yearly", "Tahunan", "tiap 12 bulan"] ] as const).map(([value, title, note]) => <button type="button" aria-pressed={frequency === value} className={frequency === value ? s.feFrequencySelected : ""} onClick={() => setFrequency(value)} key={value}><strong>{title}</strong><span>{note}</span><i/></button>)}</fieldset>
        <div className={s.feNext}><Clock size={17}/> Siklus berikutnya: <strong>{nextDate && formatDate(nextDate)}</strong></div></div><footer className={s.feDialogFooter}><button type="button" className={s.dialogCancel} onClick={() => setInitOpen(false)}>Batal</button><button type="submit" className={s.dialogConfirm}>Simpan Inisialisasi</button></footer></form>
    </dialog>
    <dialog ref={dialogInfo} className={`${s.fixedDialog} ${s.feInfoDialog}`} onClose={() => setInfoOpen(false)}><header><span><CircleAlert size={21}/></span><div><h2>Informasi Penting</h2><p>Cara kerja pencatatan Pengeluaran Tetap (Fixed Expenses)</p></div></header><div className={s.feInfoList}><section><Calendar/><div><strong>Siklus otomatis</strong><p>Periode pencatatan dibuat otomatis sesuai jadwal Mingguan, Bulanan, atau Tahunan.</p></div></section><section><Lock/><div><strong>Anti-hapus untuk akurasi audit</strong><p>Item pengeluaran tetap tidak dapat dihapus. Anda dapat mengubahnya pada periode terkait.</p></div></section><section><SquarePen/><div><strong>Edit khusus periode</strong><p>Item baru dan perubahan hanya berlaku untuk periode yang sedang dipilih.</p></div></section><section><ShieldCheck/><div><strong>Verifikasi 2 langkah</strong><p>Setuju akan memotong Total Aset dan menambah Outcome setelah konfirmasi akhir.</p></div></section></div><footer><button className={s.dialogConfirm} onClick={() => setInfoOpen(false)}>Saya Mengerti</button></footer></dialog>
  </>;

  const itemsTotal = currentPeriod?.items.reduce((n, i) => n + i.amount, 0) ?? 0;
  const itemsPaid = currentPeriod?.items.filter(i => i.paid).length ?? 0;
  const paidAmount = currentPeriod?.items.reduce((n, i) => n + (i.paid ? i.amount : 0), 0) ?? 0;
  return <>
    <article className={`${s.panel} ${s.fixedExpensesPanel} ${s.feActivePanel}`}>
      <header className={s.fixedHeader}><div><h2>Pengeluaran Tetap</h2><p>{itemsPaid}/{currentPeriod?.items.length ?? 0} lunas · {rupiah(paidAmount)} / {rupiah(itemsTotal)}</p></div><span className={s.feCyclePill}>{state.frequency === "weekly" ? "Mingguan" : state.frequency === "monthly" ? "Bulanan" : "Tahunan"}</span></header>
      <div className={s.fixedPeriodList}>{state.periods.map((period, index) => {
        const total = period.items.reduce((n, i) => n + i.amount, 0), done = period.items.filter(i => i.paid).length, paid = period.items.reduce((n, i) => n + (i.paid ? i.amount : 0), 0), remaining = total - paid, allPaid = period.items.length > 0 && done === period.items.length;
        const cycleStart = addCycle(state.initializedDate, state.frequency, index - 1);
        return <section key={period.id} className={`${s.fixedPeriodCard} ${allPaid ? s.fixedPeriodPaid : s.fixedPeriodUnpaid}`}>
          <div className={s.fixedPeriodSummary}><span className={s.fixedPeriodTop}><span className={s.fixedPeriodTitle}><strong>{period.label}</strong><span className={`${s.fixedPeriodStatus} ${allPaid ? s.fixedStatusPaid : s.fixedStatusUnpaid}`}>{allPaid ? <Check size={13}/> : <TriangleAlert size={13}/>} {allPaid ? "Lunas" : "Belum bayar"}</span></span><ChevronDown size={16}/></span><span className={s.fixedPeriodProgress}>{done}/{period.items.length} lunas · Total {rupiah(total)} · <span>Sisa {rupiah(remaining)}</span></span><small className={s.fixedCycleLine}><Calendar size={14}/> Siklus: <strong>{formatDate(cycleStart)} – {formatDate(period.dueDate)}</strong></small></div>
          <div className={s.fePeriodItems}>{period.items.map(item => <article key={item.id} className={`${s.fixedItemCard} ${item.paid ? s.fixedItemPaid : s.fixedItemUnpaid}`}><div className={s.fixedItemHeading}><strong>{item.name}</strong><Eye size={13} className={s.fixedInspectIcon}/><strong className={`${s.fixedItemAmount} ${item.paid ? s.fixedAmountPaid : s.fixedAmountUnpaid}`}>{rupiah(item.amount)}</strong></div><div className={s.feItemActions}><small className={s.fixedItemHint}>{item.paid ? <><Check size={13}/> Lunas</> : <><Clock size={13}/> Belum diverifikasi</>}</small><button type="button" onClick={() => setEditing({ periodId: period.id, item: { ...item } })} disabled={item.paid}><SquarePen size={13}/> Edit</button>{!item.paid && <button type="button" className={s.fixedPayButton} onClick={() => setVerification({ periodId: period.id, itemId: item.id })}>Bayar</button>}</div></article>)}</div>
          <button type="button" className={s.feAddItem} onClick={() => openAdd(period.id)}><Plus size={16}/> Tambah item</button>
        </section>;
      })}</div>
      {unpaid.length > 0 && <button type="button" className={s.feWarningLink} onClick={() => setWarningOpen(true)}>Lihat pengeluaran belum diverifikasi ({unpaid.length})</button>}
    </article>
    <dialog ref={dialogAdd} className={`${s.fixedDialog} ${s.feItemDialog}`} onClose={() => setAddOpen(false)}><header><div><h2>Tambah Item Baru</h2><p className={s.fePeriodContext}>{state.periods.find(p => p.id === activePeriodId)?.label}</p><p>Khusus periode ini saja, tidak mengubah template.</p></div><button type="button" className={s.dialogClose} aria-label="Tutup" onClick={() => setAddOpen(false)}><X size={19}/></button></header><form onSubmit={saveItem}><label className={s.fixedFormLabel}>Nama Pengeluaran<input value={itemName} onChange={e => setItemName(e.target.value)} placeholder="Contoh: Gaji Admin atau Listrik Toko" required/></label><label className={s.fixedFormLabel}>Nominal (Rp)<div className={s.feAmountInput}><span>Rp</span><input type="number" min="1" step="1" value={itemAmount} onChange={e => setItemAmount(e.target.value)} placeholder="Contoh: 400000" required/></div></label><footer><button type="button" className={s.dialogCancel} onClick={() => setAddOpen(false)}>Batal</button><button className={s.dialogConfirm}>Simpan Item</button></footer></form></dialog>
    <dialog ref={dialogEdit} className={`${s.fixedDialog} ${s.feItemDialog}`} onClose={() => setEditing(null)}><header><div><h2>Edit Item — {state.periods.find(p => p.id === editing?.periodId)?.label}</h2><p>Perubahan hanya berlaku untuk periode ini.</p></div><button type="button" className={s.dialogClose} aria-label="Tutup" onClick={() => setEditing(null)}><X size={19}/></button></header><form onSubmit={saveEdit}><label className={s.fixedFormLabel}>Nama Pengeluaran<input value={editing?.item.name ?? ""} onChange={e => setEditing(v => v ? { ...v, item: { ...v.item, name: e.target.value } } : v)} required/></label><label className={s.fixedFormLabel}>Nominal (Rp)<input type="number" min="1" value={editing?.item.amount ?? ""} onChange={e => setEditing(v => v ? { ...v, item: { ...v.item, amount: Number(e.target.value) } } : v)} required/></label><footer><button type="button" className={s.dialogCancel} onClick={() => setEditing(null)}>Batal</button><button className={s.dialogConfirm}>Simpan Perubahan</button></footer></form></dialog>
    <dialog ref={dialogVerify} className={`${s.fixedDialog} ${s.feVerifyDialog}`} onClose={() => setVerification(null)}><span className={s.feVerifyIcon}><TriangleAlert size={27}/></span><h2>Verifikasi Pembayaran</h2><p>Potong <strong>{target ? rupiah(target.amount) : ""}</strong> dari Total Aset untuk <strong>{target?.name}</strong> ({state.periods.find(p => p.id === verification?.periodId)?.label})?</p><footer><button className={s.dialogCancel} onClick={() => setVerification(null)}>Cek ulang</button><button className={s.dialogConfirm} onClick={confirmPayment}>Setuju</button></footer></dialog>
    <dialog ref={dialogWarning} className={`${s.fixedDialog} ${s.feWarningDialog}`} onClose={() => setWarningOpen(false)}><header className={s.feWarningHeader}><span><TriangleAlert size={19}/></span><div><h2>Pengeluaran Belum Diverifikasi</h2><p>Ringkasan item yang masih belum lunas:</p></div></header><div className={s.feWarningList}>{state.periods.map(period => { const items = period.items.filter(item => !item.paid); if (!items.length) return null; const total = items.reduce((sum, item) => sum + item.amount, 0); return <section className={s.feWarningPeriod} key={period.id}><header><strong>{period.label}</strong><b>{rupiah(total)}</b></header><div>{items.map(item => <p key={item.id}><span>{item.name}</span><b>{rupiah(item.amount)}</b></p>)}</div></section>; })}</div><footer><button className={s.dialogConfirm} onClick={() => setWarningOpen(false)}>Tutup</button></footer></dialog>
  </>;
}
