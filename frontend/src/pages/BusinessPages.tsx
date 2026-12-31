import { memo, useCallback, useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import {
  ArrowRight,
  ChartNoAxesColumn,
  CircleAlert,
  ClipboardCheck,
  CreditCard,
  Package,
  TriangleAlert,
  Wallet,
} from "lucide-react";
import {
  Area,
  AreaChart,
  CartesianGrid,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import {
  comparisonData,
  dashboardTotals,
  inventoryItems,
  products,
  type InventoryGroup,
  type Period,
} from "../data/mockBusinessData";
import AssistantWidget from "../components/AssistantWidget";
import FixedExpensesTracker from "../components/FixedExpensesTracker";
import s from "./BusinessPages.module.css";

const rupiah = (value: number) =>
  new Intl.NumberFormat("id-ID", {
    style: "currency",
    currency: "IDR",
    maximumFractionDigits: 0,
  }).format(value);

function PageHeading({ title, description }: { title: ReactNode; description: string }) {
  return (
    <header className={s.pageHeading}>
      <div>
        <p className={s.kicker}>RINGKASAN USAHA</p>
        <h1>{title}</h1>
        <p className={s.description}>{description}</p>
      </div>
    </header>
  );
}

function Metric({ label, value, note, icon, positive = false }: {
  label: string;
  value: string;
  note: string;
  icon: ReactNode;
  positive?: boolean;
}) {
  return (
    <article className={s.dashboardMetric}>
      <div className={s.dashboardMetricTop}>
        <span>{label}</span>
        <span className={s.dashboardMetricIcon}>{icon}</span>
      </div>
      <strong className={s.dashboardMetricValue}>{value}</strong>
      <p className={positive ? s.dashboardMetricPositive : ""}>{note}</p>
    </article>
  );
}

function LoadingRows({ count = 4 }: { count?: number }) {
  return (
    <div className={s.loadingRows} aria-hidden="true">
      {Array.from({ length: count }, (_, index) => <span className={s.loadingBlock} key={index} />)}
    </div>
  );
}

const SalesPerformance = memo(function SalesPerformance() {
  const [period, setPeriod] = useState<Period>("bulanan");
  const selectedData = comparisonData[period];

  return (
    <article className={`${s.panel} ${s.salesPanel}`}>
      <header className={s.salesHeader}>
        <div>
          <h2>Performance Penjualan</h2>
          <p>Bagaimana pemasukan dan pengeluaran bergerak?</p>
        </div>
        <div className={s.periodTabs} role="group" aria-label="Periode grafik">
          {([
            ["harian", "Harian"],
            ["mingguan", "Mingguan"],
            ["bulanan", "Bulanan"],
            ["tahunan", "Tahunan"],
            ["semua", "Semua"],
          ] as const).map(([value, label]) => (
            <button key={value} type="button" aria-pressed={period === value} onClick={() => setPeriod(value)}>{label}</button>
          ))}
        </div>
      </header>
      <div className={s.chartLegend}>
        <span><i className={s.incomeLegend} />Income</span>
        <span><i className={s.outcomeLegend} />Outcome</span>
      </div>
      <div className={s.salesChart}>
        <ResponsiveContainer width="100%" height="100%">
          <AreaChart data={selectedData} margin={{ top: 10, right: 8, bottom: 0, left: 0 }}>
            <defs>
              <linearGradient id="incomeFill" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stopColor="var(--chart-income)" stopOpacity={0.22} />
                <stop offset="100%" stopColor="var(--chart-income)" stopOpacity={0} />
              </linearGradient>
              <linearGradient id="outcomeFill" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stopColor="var(--chart-outcome)" stopOpacity={0.16} />
                <stop offset="100%" stopColor="var(--chart-outcome)" stopOpacity={0} />
              </linearGradient>
            </defs>
            <CartesianGrid stroke="var(--border)" vertical={false} />
            <XAxis dataKey="label" tickLine={false} axisLine={false} tick={{ fill: "var(--text-muted)", fontSize: 11 }} />
            <YAxis
              width={36}
              ticks={[0, 4_000_000, 7_000_000, 11_000_000, 14_000_000]}
              domain={[0, 14_000_000]}
              tickLine={false}
              axisLine={false}
              tick={{ fill: "var(--text-muted)", fontSize: 11 }}
              tickFormatter={(value: number) => `${value === 0 ? 0 : value / 1_000_000} jt`}
            />
            <Tooltip
              content={({ active, payload, label }) => active && payload?.length ? (
                <div className={s.salesTooltip}>{rupiah(Number(payload[0].value))} - {label}</div>
              ) : null}
            />
            <Area type="monotone" dataKey="income" name="Income" stroke="var(--chart-income)" strokeWidth={2.5} fill="url(#incomeFill)" dot={{ r: 3, fill: "var(--chart-income)", stroke: "white", strokeWidth: 1 }} activeDot={{ r: 4 }} />
            <Area type="monotone" dataKey="outcome" name="Outcome" stroke="var(--chart-outcome)" strokeWidth={2.5} fill="url(#outcomeFill)" dot={{ r: 3, fill: "var(--chart-outcome)", stroke: "white", strokeWidth: 1 }} activeDot={{ r: 4 }} />
          </AreaChart>
        </ResponsiveContainer>
      </div>
      <footer className={s.expenseBreakdown}>
        <span>Pengeluaran tetap <strong>{rupiah(dashboardTotals.fixedExpense)}</strong></span>
        <span>Pengeluaran tidak tetap <strong>{rupiah(dashboardTotals.variableExpense)}</strong></span>
      </footer>
    </article>
  );
});

export function DashboardPage({ themeControl }: { themeControl?: ReactNode }) {
  const [showTransactionInfo, setShowTransactionInfo] = useState(false);
  const [totalAsset, setTotalAsset] = useState(dashboardTotals.netProfit);
  const [outcome, setOutcome] = useState(dashboardTotals.fixedExpense + dashboardTotals.variableExpense);
  const transactionDialog = useRef<HTMLDialogElement>(null);
  const handleFixedBalancesChange = useCallback(({ totalAsset: nextAsset, outcome: nextOutcome }: { totalAsset: number; outcome: number }) => {
    setTotalAsset(nextAsset);
    setOutcome(nextOutcome);
  }, []);

  useEffect(() => {
    const dialog = transactionDialog.current;
    if (!dialog) return;
    if (showTransactionInfo && !dialog.open) dialog.showModal();
    if (!showTransactionInfo && dialog.open) dialog.close();
  }, [showTransactionInfo]);

  return (
    <>
      <header className={s.dashboardHeader}>
        <div className={s.dashboardHeadingCopy}>
          <p className={s.kicker}>RINGKASAN USAHA</p>
          <h1>Halo <i className="serif">Mey!</i> Begini kondisi tokomu</h1>
          <p className={s.description}>Ringkasan pemasukan, biaya, dan transaksi memakai data contoh Juni 2026.</p>
        </div>
        <div className={s.dashboardHeaderActions}>
          <button type="button" className={s.recordTransactionButton} onClick={() => setShowTransactionInfo(true)}>
            + Catat Transaksi
          </button>
          {themeControl}
        </div>
      </header>

      <section className={s.dashboardTopGrid} aria-label="Ringkasan keuangan">
        <article className={s.assetCard}>
          <header>
            <strong>Total Aset</strong>
            <button type="button" onClick={() => setShowTransactionInfo(true)}>+ Catat</button>
          </header>
          <div className={s.assetValueLine}>
            <strong>{rupiah(totalAsset)}</strong>
            <span><ArrowRight size={13} aria-hidden="true" /> +15,8%</span>
          </div>
          <p>Margin bersih {new Intl.NumberFormat("id-ID").format(dashboardTotals.profitMargin)}%</p>
          <small>Updated just now</small>
        </article>

        <div className={s.dashboardMetricGrid}>
          <Metric label="Income" value={rupiah(dashboardTotals.income)} note="Bulan ini" icon={<Wallet size={15} aria-hidden="true" />} />
          <Metric label="Outcome" value={rupiah(outcome)} note="Tetap & tidak tetap" icon={<CreditCard size={15} aria-hidden="true" />} />
          <Metric label="Laba" value={rupiah(dashboardTotals.netProfit)} note={`Margin ${new Intl.NumberFormat("id-ID").format(dashboardTotals.profitMargin)}%`} icon={<Wallet size={15} aria-hidden="true" />} />
          <Metric label="Arus keuangan" value={rupiah(dashboardTotals.cashFlow)} note="Positif" icon={<ChartNoAxesColumn size={15} aria-hidden="true" />} positive />
          <Metric label="Target Bulanan" value={`${dashboardTotals.monthlyTargetProgress}%`} note={`Target ${(dashboardTotals.monthlyTarget / 1_000_000).toLocaleString("id-ID")}jt`} icon={<CircleAlert size={15} aria-hidden="true" />} />
          <Metric label="Transaksi Selesai" value={`${dashboardTotals.completedOrders} Pesanan`} note={`Avg Rp ${(dashboardTotals.averageOrderValue / 1_000).toLocaleString("id-ID")}rb`} icon={<ClipboardCheck size={15} aria-hidden="true" />} />
        </div>
      </section>

      <section className={s.dashboardGrid} aria-label="Grafik dan transaksi">
        <SalesPerformance />
        <FixedExpensesTracker onBalancesChange={handleFixedBalancesChange} />
      </section>

      <AssistantWidget />

      <dialog ref={transactionDialog} className={s.transactionInfoDialog} onClose={() => setShowTransactionInfo(false)}>
        <button type="button" className={s.dialogClose} aria-label="Tutup" onClick={() => setShowTransactionInfo(false)}>×</button>
        <h2>Catat transaksi</h2>
        <p>Dashboard ini masih memakai data contoh Juni 2026. Pencatatan transaksi belum tersambung.</p>
        <button type="button" className={s.dialogConfirm} onClick={() => setShowTransactionInfo(false)}>Mengerti</button>
      </dialog>
    </>
  );
}

function TrendLabel({ trend }: { trend: "naik" | "stabil" | "menurun" }) {
  const labels = { naik: "Tren naik", stabil: "Stabil", menurun: "Menurun" };
  return <span className={`${s.trendBadge} ${s[trend]}`}>{labels[trend]}</span>;
}

export function BusinessPerformancePage() {
  const rankedProducts = products
    .map((product) => ({ ...product, totalMargin: (product.sellingPrice - product.cost) * product.unitsSold }))
    .sort((a, b) => b.totalMargin - a.totalMargin);

  return (
    <>
      <PageHeading
        title={<>Performa <i className="serif">bisnis</i></>}
        description="Bandingkan margin produk dengan arah permintaan di data contoh."
      />
      <section className={s.panel}>
        <header className={s.panelHeading}>
          <div>
            <h2>Produk paling menguntungkan</h2>
            <p>Urutan berdasarkan estimasi margin total per produk.</p>
          </div>
          <span className={s.dataLabel}>Data contoh</span>
        </header>
        <div className={s.productList}>
          {rankedProducts.map((product, index) => (
            <article className={s.productRow} key={product.id}>
              <span className={s.rankNumber}>{String(index + 1).padStart(2, "0")}</span>
              <div className={s.productName}>
                <strong>{product.name}</strong>
                <small>Kode {product.id}</small>
              </div>
              <div><small>Terjual</small><strong>{product.unitsSold} unit</strong></div>
              <div><small>Harga jual</small><strong>{rupiah(product.sellingPrice)}</strong></div>
              <div><small>Modal per unit</small><strong>{rupiah(product.cost)}</strong></div>
              <div className={s.marginTotal}><small>Total margin</small><strong>{rupiah(product.totalMargin)}</strong></div>
              <TrendLabel trend={product.trend} />
            </article>
          ))}
        </div>
      </section>

      <section className={s.insightSection}>
        <div className={s.insightIntro}>
          <p className={s.kicker}>TREN PASAR</p>
          <h2>Yang perlu diperhatikan</h2>
        </div>
        <div className={s.insightList}>
          {products.map((product) => (
            <article className={s.insightRow} key={product.id}>
              <div className={s.insightTitle}><strong>{product.name}</strong><TrendLabel trend={product.trend} /></div>
              <p>{product.insight}</p>
            </article>
          ))}
        </div>
      </section>
    </>
  );
}

const inventoryTabs: Array<{ id: InventoryGroup; label: string; description: string }> = [
  { id: "menipis", label: "Stok habis / menipis", description: "Barang yang perlu segera diperiksa atau dipesan." },
  { id: "lambat", label: "Stok menumpuk", description: "Barang dengan perputaran lambat dan stok relatif tinggi." },
  { id: "tinggi", label: "Banyak dibeli", description: "Barang dengan permintaan tinggi pada data contoh." },
];

export function InventoryPage() {
  const [activeGroup, setActiveGroup] = useState<InventoryGroup>("menipis");
  const [tabPending, setTabPending] = useState(false);
  const tabTimer = useRef<number | undefined>(undefined);
  const tab = inventoryTabs.find((item) => item.id === activeGroup) ?? inventoryTabs[0];
  const visibleItems = inventoryItems.filter((item) => item.group === activeGroup);

  useEffect(() => () => {
    if (tabTimer.current !== undefined) window.clearTimeout(tabTimer.current);
  }, []);

  function selectGroup(group: InventoryGroup) {
    setActiveGroup(group);
    setTabPending(true);
    if (tabTimer.current !== undefined) window.clearTimeout(tabTimer.current);
    tabTimer.current = window.setTimeout(() => {
      setTabPending(false);
      tabTimer.current = undefined;
    }, 450);
  }

  return (
    <>
      <PageHeading
        title={<>Permintaan & <i className="serif">persediaan</i></>}
        description="Cocokkan stok yang tersedia dengan rata-rata penjualan."
      />
      <div className={s.inventoryTabs} role="group" aria-label="Filter kelompok persediaan">
        {inventoryTabs.map((item) => {
          const count = inventoryItems.filter((product) => product.group === item.id).length;
          return (
            <button
              type="button"
              aria-pressed={activeGroup === item.id}
              className={activeGroup === item.id ? s.selectedTab : ""}
              key={item.id}
              onClick={() => selectGroup(item.id)}
            >
              <span>{item.label}</span><strong>{count}</strong>
            </button>
          );
        })}
      </div>
      <section
        className={`${s.panel} ${s.inventoryPanel}`}
      >
        <header className={s.panelHeading}>
          <div><h2>{tab.label}</h2><p>{tab.description}</p></div>
          <span className={s.dataLabel}>Data contoh</span>
        </header>
        {tabPending ? (
          <div className={s.tabLoading} role="status" aria-label="Memuat daftar persediaan">
            <span className={s.screenReaderOnly}>Memuat daftar persediaan...</span>
            <LoadingRows count={4} />
          </div>
        ) : visibleItems.length === 0 ? (
          <p className={s.emptyState}>Belum ada produk dalam kelompok ini. Perbarui data stok untuk melihat rekomendasi.</p>
        ) : (
          <div className={s.inventoryList}>
            {visibleItems.map((item) => (
              <article className={s.inventoryRow} key={item.id}>
                <div className={s.inventoryProduct}>
                  <span className={`${s.stockIcon} ${s[activeGroup]}`} aria-hidden="true">
                    {activeGroup === "menipis" ? <TriangleAlert size={18} /> : activeGroup === "lambat" ? <Package size={18} /> : <ClipboardCheck size={18} />}
                  </span>
                  <span><strong>{item.name}</strong><small>Kode {item.id}</small></span>
                </div>
                <div><small>Stok saat ini</small><strong>{item.stock} unit</strong></div>
                <div><small>Rata-rata terjual / bulan</small><strong>{item.averageSold} unit</strong></div>
                <p className={`${s.recommendation} ${s[activeGroup]}`}>{item.recommendation}</p>
              </article>
            ))}
          </div>
        )}
      </section>
    </>
  );
}

type Scenario = "profit" | "inventory" | "bep" | "strategy";

const scenarioTabs: Array<{ id: Scenario; title: string; description: string }> = [
  { id: "profit", title: "Kalkulator laba produk", description: "Hitung margin dan estimasi hasil penjualan." },
  { id: "inventory", title: "Rekomendasi stok", description: "Pilih stok yang perlu ditambah atau dikurangi." },
  { id: "bep", title: "Modal & BEP", description: "Perkirakan waktu untuk menutup modal." },
  { id: "strategy", title: "Kelayakan bisnis", description: "Tinjau kondisi pasar dan langkah berikutnya." },
];

export function DecisionSimulatorPage() {
  const [scenario, setScenario] = useState<Scenario>("profit");
  const [scenarioPending, setScenarioPending] = useState(false);
  const scenarioTimer = useRef<number | undefined>(undefined);
  const [productId, setProductId] = useState(products[0].id);
  const selectedProduct = products.find((product) => product.id === productId) ?? products[0];
  const [sellingPrice, setSellingPrice] = useState(String(selectedProduct.sellingPrice));
  const [unitCost, setUnitCost] = useState(String(selectedProduct.cost));
  const [quantity, setQuantity] = useState("20");
  const [capital, setCapital] = useState("5000000");
  const [monthlySales, setMonthlySales] = useState("10000000");
  const [monthlyMargin, setMonthlyMargin] = useState("30");
  const [profitCalculated, setProfitCalculated] = useState(false);
  const [bepCalculated, setBepCalculated] = useState(false);

  useEffect(() => () => {
    if (scenarioTimer.current !== undefined) window.clearTimeout(scenarioTimer.current);
  }, []);

  function changeScenario(nextScenario: Scenario) {
    setScenario(nextScenario);
    setScenarioPending(true);
    if (scenarioTimer.current !== undefined) window.clearTimeout(scenarioTimer.current);
    scenarioTimer.current = window.setTimeout(() => {
      setScenarioPending(false);
      scenarioTimer.current = undefined;
    }, 450);
  }

  const perUnitProfit = Number(sellingPrice) - Number(unitCost);
  const unitCount = Math.max(0, Number(quantity) || 0);
  const totalProfit = perUnitProfit * unitCount;
  const profitRate = Number(sellingPrice) > 0 ? (perUnitProfit / Number(sellingPrice)) * 100 : 0;
  const estimatedMonthlyProfit = (Number(monthlySales) || 0) * (Number(monthlyMargin) || 0) / 100;
  const paybackMonths = estimatedMonthlyProfit > 0 ? (Number(capital) || 0) / estimatedMonthlyProfit : null;
  const possible = products.some((product) => product.trend === "naik" && product.sellingPrice > product.cost);

  function updateProduct(id: string) {
    const product = products.find((item) => item.id === id);
    if (!product) return;
    setProductId(id);
    setSellingPrice(String(product.sellingPrice));
    setUnitCost(String(product.cost));
    setProfitCalculated(false);
  }

  function submitProfit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setProfitCalculated(true);
  }

  function submitBep(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setBepCalculated(true);
  }

  const activeTab = scenarioTabs.find((tab) => tab.id === scenario) ?? scenarioTabs[0];

  return (
    <>
      <PageHeading
        title={<>AI Agent <i className="serif">Support</i></>}
        description="Uji keputusan usaha memakai kalkulasi lokal dari data contoh."
      />
      <nav className={s.scenarioNav} aria-label="Pilih mode simulasi">
        {scenarioTabs.map((tab) => (
          <button
            type="button"
            key={tab.id}
            className={scenario === tab.id ? s.scenarioActive : ""}
            aria-pressed={scenario === tab.id}
            onClick={() => changeScenario(tab.id)}
          >
            <span>{tab.title}</span><small>{tab.description}</small>
          </button>
        ))}
      </nav>

      {scenarioPending ? (
        <section className={s.simulatorGrid} role="status" aria-label="Memuat hasil simulasi">
          <span className={s.screenReaderOnly}>Memuat hasil simulasi...</span>
          <article className={`${s.panel} ${s.inputPanel} ${s.loadingPanel}`} aria-hidden="true"><LoadingRows count={5} /></article>
          <article className={`${s.panel} ${s.resultPanel} ${s.loadingPanel}`} aria-hidden="true"><LoadingRows count={4} /></article>
        </section>
      ) : (
      <section className={s.simulatorGrid} aria-label={`Mode simulasi: ${activeTab.title}`}>
        <article className={`${s.panel} ${s.inputPanel}`}>
          <header className={s.panelHeading}>
            <div><p className={s.kicker}>PANEL INPUT</p><h2>{activeTab.title}</h2></div>
            <span className={s.dataLabel}>Data contoh</span>
          </header>

          {scenario === "profit" && (
            <form className={s.scenarioForm} onSubmit={submitProfit}>
              <label>Produk
                <select value={productId} onChange={(event) => updateProduct(event.target.value)}>
                  {products.map((product) => <option value={product.id} key={product.id}>{product.name}</option>)}
                </select>
              </label>
              <div className={s.formColumns}>
                <label>Harga jual per unit (Rp)
                  <input type="number" min="0" value={sellingPrice} onChange={(event) => { setSellingPrice(event.target.value); setProfitCalculated(false); }} />
                </label>
                <label>Modal per unit (Rp)
                  <input type="number" min="0" value={unitCost} onChange={(event) => { setUnitCost(event.target.value); setProfitCalculated(false); }} />
                </label>
              </div>
              <label>Jumlah unit yang disimulasikan
                <input type="number" min="0" value={quantity} onChange={(event) => { setQuantity(event.target.value); setProfitCalculated(false); }} />
              </label>
              <button type="submit" className={s.primaryButton}>Hitung estimasi laba</button>
            </form>
          )}

          {scenario === "inventory" && (
            <div className={s.recommendationInputs}>
              <p>Prioritas rekomendasi ditentukan dari perbandingan stok saat ini dengan rata-rata penjualan bulanan.</p>
              {inventoryItems.map((item) => (
                <div className={s.recommendationInputRow} key={item.id}>
                  <span><strong>{item.name}</strong><small>Stok {item.stock} unit, terjual rata-rata {item.averageSold} unit per bulan</small></span>
                  <span className={`${s.actionBadge} ${item.group === "menipis" || item.group === "tinggi" ? s.actionAdd : s.actionReduce}`}>
                    {item.group === "menipis" || item.group === "tinggi" ? "Tambah stok" : "Kurangi stok"}
                  </span>
                </div>
              ))}
            </div>
          )}

          {scenario === "bep" && (
            <form className={s.scenarioForm} onSubmit={submitBep}>
              <label>Modal yang akan diinvestasikan (Rp)
                <input type="number" min="0" value={capital} onChange={(event) => { setCapital(event.target.value); setBepCalculated(false); }} />
              </label>
              <label>Estimasi penjualan bulanan (Rp)
                <input type="number" min="0" value={monthlySales} onChange={(event) => { setMonthlySales(event.target.value); setBepCalculated(false); }} />
              </label>
              <label>Perkiraan margin laba (%)
                <input type="number" min="0" max="100" value={monthlyMargin} onChange={(event) => { setMonthlyMargin(event.target.value); setBepCalculated(false); }} />
              </label>
              <button type="submit" className={s.primaryButton}>Hitung titik impas</button>
            </form>
          )}

          {scenario === "strategy" && (
            <div className={s.strategyInputs}>
              <div className={s.strategyReadout}><span>Produk dengan tren naik</span><strong>{products.filter((product) => product.trend === "naik").length} produk contoh</strong></div>
              <div className={s.strategyReadout}><span>Produk dengan margin positif</span><strong>{products.filter((product) => product.sellingPrice > product.cost).length} produk contoh</strong></div>
              <p>Simulasi menilai margin jual dan tren pada daftar produk contoh. Hasilnya bukan kepastian keberhasilan.</p>
            </div>
          )}
        </article>

        <article className={`${s.panel} ${s.resultPanel}`} aria-live="polite">
          <header className={s.panelHeading}>
            <div><p className={s.kicker}>HASIL SIMULASI</p><h2>{activeTab.title}</h2></div>
            {scenario === "strategy" && (possible ? <ClipboardCheck size={22} aria-hidden="true" /> : <CircleAlert size={22} aria-hidden="true" />)}
          </header>

          {scenario === "profit" && (
            <div className={s.resultContent}>
              {!profitCalculated ? (
                <p className={s.resultPrompt}>Atur harga, modal, dan jumlah unit. Jalankan hitung estimasi untuk melihat hasil.</p>
              ) : (
                <>
                  <p className={s.resultLead}>Margin total untuk {selectedProduct.name}</p>
                  <strong className={s.resultValue}>{rupiah(totalProfit)}</strong>
                  <div className={s.resultBreakdown}>
                    <span>Laba per unit <strong>{rupiah(perUnitProfit)}</strong></span>
                    <span>Margin per unit <strong>{new Intl.NumberFormat("id-ID", { maximumFractionDigits: 1 }).format(profitRate)}%</strong></span>
                    <span>Jumlah unit <strong>{unitCount} unit</strong></span>
                  </div>
                  <p className={perUnitProfit >= 0 ? s.resultPositive : s.resultNegative}>
                    {perUnitProfit >= 0 ? "Harga jual menutup modal per unit." : "Harga jual lebih rendah dari modal per unit."}
                  </p>
                </>
              )}
            </div>
          )}

          {scenario === "inventory" && (
            <div className={s.resultContent}>
              <p className={s.resultLead}>Prioritas dari data permintaan</p>
              <div className={s.inventoryAdvice}>
                <section><h3>Tambah atau cek ulang</h3>{inventoryItems.filter((item) => item.group !== "lambat").map((item) => <p key={item.id}><strong>{item.name}:</strong> {item.recommendation}</p>)}</section>
                <section><h3>Kurangi pembelian</h3>{inventoryItems.filter((item) => item.group === "lambat").map((item) => <p key={item.id}><strong>{item.name}:</strong> {item.recommendation}</p>)}</section>
              </div>
            </div>
          )}

          {scenario === "bep" && (
            <div className={s.resultContent}>
              {!bepCalculated ? (
                <p className={s.resultPrompt}>Masukkan modal, estimasi penjualan, dan margin laba untuk menghitung titik impas.</p>
              ) : paybackMonths === null ? (
                <p className={s.resultNegative}>Perkiraan laba bulanan harus lebih dari Rp 0 agar waktu balik modal dapat dihitung.</p>
              ) : (
                <>
                  <p className={s.resultLead}>Perkiraan laba bulanan: {rupiah(estimatedMonthlyProfit)}</p>
                  <strong className={s.resultValue}>{new Intl.NumberFormat("id-ID", { maximumFractionDigits: 1 }).format(paybackMonths)} bulan</strong>
                  <div className={s.resultBreakdown}>
                    <span>Setara dengan <strong>{new Intl.NumberFormat("id-ID", { maximumFractionDigits: 1 }).format(paybackMonths * 4.345)} minggu</strong></span>
                    <span>Modal simulasi <strong>{rupiah(Number(capital) || 0)}</strong></span>
                  </div>
                  <p className={s.resultFootnote}>Perhitungan menganggap penjualan dan margin bulanan tetap.</p>
                </>
              )}
            </div>
          )}

          {scenario === "strategy" && (
            <div className={s.resultContent}>
              <p className={possible ? s.verdictPossible : s.verdictNotPossible}>
                {possible ? "Layak diuji dalam skala kecil" : "Belum layak berdasarkan data contoh"}
              </p>
              <p className={s.resultPrompt}>Hasil memakai aturan sederhana: ada produk bermargin positif dengan tren naik.</p>
              <h3>Langkah yang bisa dilakukan</h3>
              <ol className={s.actionSteps}>
                <li>Uji pemesanan ulang pada produk yang trennya naik, mulai dari jumlah kecil.</li>
                <li>Catat biaya bahan dan biaya rutin sebelum mengubah harga jual.</li>
                <li>Tinjau penjualan dan stok setiap bulan, lalu sesuaikan jumlah pesanan.</li>
              </ol>
            </div>
          )}
        </article>
      </section>
      )}
    </>
  );
}
