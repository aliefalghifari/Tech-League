import { Component, lazy, Suspense, useEffect, useRef, useState, type ErrorInfo, type FormEvent, type ReactNode } from "react";
import {
  ArrowLeft,
  TriangleAlert as AlertTriangle,
  ChartNoAxesColumn,
  CircleAlert,
  Check,
  ClipboardCheck,
  Eye,
  EyeOff,
  Lock,
  LogOut,
  Mail,
  Menu,
  Moon,
  Package,
  ShoppingBag,
  Sparkles,
  Store,
  Sun,
  User,
  X,
} from "lucide-react";
import {
  BrowserRouter,
  Link,
  Navigate,
  NavLink,
  Route,
  Routes,
  useLocation,
  useNavigate,
} from "react-router-dom";
import { APP_NAME, APP_SUFFIX, authCopy } from "./data/copy";
import authDoodleDark from "./assets/doodle-bg-dark.svg";
import authDoodleLight from "./assets/doodle-bg-light.svg";
import { getApiErrorMessage } from "./lib/api";
import { AuthProvider, useAuth } from "./lib/auth-context";
import { register, signIn, signOut } from "./lib/auth";
import LandingPage from "./pages/LandingPage";
import s from "./App.module.css";

const DashboardPage = lazy(() => import("./pages/BusinessPages").then((pages) => ({ default: pages.DashboardPage })));
const BusinessPerformancePage = lazy(() => import("./pages/BusinessPages").then((pages) => ({ default: pages.BusinessPerformancePage })));
const DecisionSimulatorPage = lazy(() => import("./pages/BusinessPages").then((pages) => ({ default: pages.DecisionSimulatorPage })));
const InventoryPage = lazy(() => import("./pages/BusinessPages").then((pages) => ({ default: pages.InventoryPage })));
const OrdersPage = lazy(() => import("./pages/OrdersPage"));

function Theme({ className = "" }: { className?: string }) {
  const [dark, setDark] = useState(document.documentElement.dataset.theme === "dark");

  function toggleTheme() {
    const nextTheme = dark ? "light" : "dark";
    document.documentElement.dataset.theme = nextTheme;
    localStorage.setItem("theme", nextTheme);
    setDark(!dark);
  }

  return (
    <button
      type="button"
      className={`${s.theme} ${className}`}
      aria-label={dark ? "Gunakan tema terang" : "Gunakan tema gelap"}
      onClick={toggleTheme}
    >
      {dark ? <Sun size={20} aria-hidden="true" /> : <Moon size={20} aria-hidden="true" />}
    </button>
  );
}

function Logo() {
  return (
    <div className={s.logo}>
      <span className={s.logoIcon}><Store size={22} aria-hidden="true" /></span>
      <span>{APP_NAME} <b>{APP_SUFFIX}</b></span>
    </div>
  );
}

function SkeletonBlock({ className = "" }: { className?: string }) {
  return <span className={`${s.skeletonBlock} ${className}`} aria-hidden="true" />;
}

function SkeletonCard({ className = "", children }: { className?: string; children?: ReactNode }) {
  return <section className={`${s.skeletonCard} ${className}`} aria-hidden="true">{children}</section>;
}

function SkeletonRows({ count = 4 }: { count?: number }) {
  return (
    <div className={s.skeletonRows} aria-hidden="true">
      {Array.from({ length: count }, (_, index) => <SkeletonBlock key={index} />)}
    </div>
  );
}

function PageSkeleton({ path }: { path: string }) {
  const page = path.split("/")[1];

  if (page === "pesanan") {
    const shimmer = "animate-order-shimmer rounded bg-slate-200/80";
    return (
      <div className="flex min-w-0 flex-col gap-4 pb-24" role="status" aria-label="Memuat halaman pesanan">
        <div className="flex items-center justify-between gap-3">
          <div className="flex min-w-0 flex-1 flex-col gap-1.5">
            <span className={`${shimmer} h-3 w-28`} />
            <span className={`${shimmer} h-8 w-32`} />
            <span className={`${shimmer} h-3 w-96 max-w-full`} />
          </div>
          <div className="flex shrink-0 items-center gap-2.5"><span className={`${shimmer} h-9 w-36 rounded-xl`} /><span className={`${shimmer} h-9 w-9 rounded-full`} /></div>
        </div>
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4">
          {Array.from({ length: 4 }, (_, i) => <div key={i} className="overflow-hidden rounded-xl border border-slate-100 bg-white"><div className="flex flex-col gap-2 p-3.5"><div className="flex items-center justify-between"><span className={`${shimmer} h-3 w-24`} /><span className={`${shimmer} h-8 w-8 rounded-lg`} /></div><span className={`${shimmer} mt-1 h-7 w-16`} /><span className={`${shimmer} h-3 w-14`} /></div><div className="border-t border-[#BFDBFE]/40 bg-[#EAF1FE]/60 px-3.5 py-2.5"><span className={`${shimmer} block h-2.5 w-24`} /></div></div>)}
        </div>
        <div className="rounded-xl border border-[#BFDBFE]/60 bg-[#F8FAFC] p-3.5"><div className="flex gap-2.5"><span className={`${shimmer} mt-0.5 h-4 w-4 shrink-0 rounded`} /><div className="flex min-w-0 flex-1 flex-col gap-2"><span className={`${shimmer} h-4 w-80 max-w-full`} /><span className={`${shimmer} h-3 w-full`} /><span className={`${shimmer} h-3 w-4/5`} /><div className="mt-1 flex flex-wrap gap-2"><span className={`${shimmer} h-7 w-32 rounded-lg`} /><span className={`${shimmer} h-7 w-28 rounded-lg`} /></div></div></div></div>
        <div className="flex gap-2 overflow-hidden">{[14, 24, 28, 16, 16, 32].map((w, i) => <span key={i} className={`${shimmer} h-7 shrink-0 rounded-full`} style={{ width: `${w * 4}px` }} />)}</div>
        <div className="flex flex-wrap items-center justify-between gap-2"><div className="flex min-w-0 flex-1 flex-wrap gap-2"><span className={`${shimmer} h-8 w-64 rounded-lg`} /><span className={`${shimmer} h-8 w-36 rounded-lg`} /><span className={`${shimmer} h-8 w-40 rounded-lg`} /><span className={`${shimmer} h-8 w-28 rounded-lg`} /></div><span className={`${shimmer} h-8 w-28 rounded-lg`} /></div>
        <section className="overflow-hidden rounded-2xl border border-slate-200 bg-white"><div className="border-b border-slate-100 px-4 py-3"><span className={`${shimmer} mb-2 block h-4 w-32`} /><span className={`${shimmer} block h-3 w-40`} /></div><div className="overflow-x-auto"><table className="w-full min-w-[1050px] border-collapse"><thead className="bg-slate-50"><tr>{["w-4", "w-24", "w-24", "w-20", "w-24", "w-32", "w-16", "w-24"].map((w, i) => <th key={i} className="px-3 py-3.5 first:pl-5 last:pr-5"><span className={`${shimmer} block h-3 ${w}`} /></th>)}</tr></thead><tbody>{Array.from({ length: 5 }, (_, row) => <tr key={row} className="border-t border-slate-100">{["w-4", "w-24", "w-24", "w-20", "w-24", "w-28", "w-12", "w-14"].map((w, col) => <td key={col} className="px-3 py-3.5 first:pl-5 last:pr-5"><span className={`${shimmer} block h-3 ${w}`} />{(col === 1 || col === 4 || col === 5) && <span className={`${shimmer} mt-2 block h-2.5 w-16 opacity-60`} />}</td>)}</tr>)}</tbody></table></div></section>
      </div>
    );
  }

  return (
    <div className={s.pageSkeleton} role="status" aria-label="Memuat halaman">
      <span className={s.srOnly}>Memuat halaman...</span>
      <div className={s.skeletonHeading}>
        <div className={s.skeletonHeadingCopy}>
          <SkeletonBlock className={s.skeletonEyebrow} />
          <SkeletonBlock className={s.skeletonTitle} />
          <SkeletonBlock className={s.skeletonDescription} />
        </div>
        {page === "dashboard" && (
          <div className={s.skeletonActions} aria-hidden="true">
            <SkeletonBlock className={s.skeletonActionPrimary} />
            <SkeletonBlock className={s.skeletonActionIcon} />
          </div>
        )}
      </div>
      {page === "dashboard" ? (
        <>
          <div className={s.skeletonTopGrid}>
            <SkeletonCard className={s.skeletonAsset}>
              <div className={s.skeletonAssetTop}>
                <SkeletonBlock className={s.skeletonAssetLabel} />
                <SkeletonBlock className={s.skeletonAssetAction} />
              </div>
              <div className={s.skeletonAssetValueLine}>
                <SkeletonBlock className={s.skeletonAssetValue} />
                <SkeletonBlock className={s.skeletonAssetDelta} />
              </div>
              <SkeletonBlock className={s.skeletonAssetNote} />
              <SkeletonBlock className={s.skeletonAssetUpdated} />
            </SkeletonCard>
            <div className={s.skeletonMetrics}>
              {Array.from({ length: 6 }, (_, index) => (
                <SkeletonCard key={index} className={s.skeletonMetric}>
                  <div className={s.skeletonMetricTop}>
                    <SkeletonBlock className={s.skeletonMetricLabel} />
                    <SkeletonBlock className={s.skeletonMetricIcon} />
                  </div>
                  <SkeletonBlock className={s.skeletonMetricValue} />
                  <SkeletonBlock className={s.skeletonMetricNote} />
                </SkeletonCard>
              ))}
            </div>
          </div>
          <div className={s.skeletonDashboard}>
            <SkeletonCard className={s.skeletonSalesPanel}>
              <div className={s.skeletonSalesHeader}>
                <div className={s.skeletonSalesTitle}>
                  <SkeletonBlock className={s.skeletonSalesTitleBlock} />
                  <SkeletonBlock className={s.skeletonSalesSubtitle} />
                </div>
                <div className={s.skeletonPeriodTabs}>
                  {Array.from({ length: 5 }, (_, index) => (
                    <SkeletonBlock key={index} className={index === 2 ? s.skeletonPeriodActive : s.skeletonPeriodTab} />
                  ))}
                </div>
              </div>
              <div className={s.skeletonLegend}>
                <span><SkeletonBlock className={s.skeletonLegendDot} /><SkeletonBlock className={s.skeletonLegendText} /></span>
                <span><SkeletonBlock className={s.skeletonLegendDot} /><SkeletonBlock className={s.skeletonLegendText} /></span>
              </div>
              <div className={s.skeletonGraph}>
                <div className={s.skeletonGridLines}>
                  {Array.from({ length: 5 }, (_, index) => <SkeletonBlock key={index} className={s.skeletonGridLine} />)}
                </div>
                <svg className={s.skeletonPlot} viewBox="0 0 600 200" preserveAspectRatio="none" aria-hidden="true">
                  <path className={s.skeletonIncomeCurve} d="M0 142 C70 130 75 118 140 120 S225 96 280 101 S360 112 420 80 S520 54 600 40" />
                  <path className={s.skeletonOutcomeCurve} d="M0 168 C70 164 80 152 140 158 S225 142 280 147 S360 153 420 130 S520 123 600 112" />
                </svg>
              </div>
              <div className={s.skeletonExpenseFooter}>
                <span><SkeletonBlock className={s.skeletonExpenseLabel} /><SkeletonBlock className={s.skeletonExpenseValue} /></span>
                <span><SkeletonBlock className={s.skeletonExpenseLabel} /><SkeletonBlock className={s.skeletonExpenseValue} /></span>
              </div>
            </SkeletonCard>
            <div className={s.skeletonSide}>
              <SkeletonCard className={s.skeletonMix}>
                <div className={s.skeletonSectionHeading}>
                  <SkeletonBlock className={s.skeletonSectionTitle} />
                  <SkeletonBlock className={s.skeletonSectionSubtitle} />
                </div>
                <div className={s.skeletonDonutRow}>
                  <SkeletonBlock className={s.skeletonDonut} />
                  <div className={s.skeletonMixLegend}>
                    {Array.from({ length: 3 }, (_, index) => (
                      <span key={index}>
                        <SkeletonBlock className={s.skeletonLegendDot} />
                        <SkeletonBlock className={s.skeletonMixLegendName} />
                        <SkeletonBlock className={s.skeletonMixLegendValue} />
                      </span>
                    ))}
                  </div>
                </div>
              </SkeletonCard>
              <SkeletonCard className={s.skeletonTransactions}>
                <div className={s.skeletonSectionHeading}>
                  <SkeletonBlock className={s.skeletonSectionTitle} />
                  <SkeletonBlock className={s.skeletonSectionSubtitle} />
                </div>
                <div className={s.skeletonTransactionList}>
                  {Array.from({ length: 3 }, (_, index) => (
                    <div className={s.skeletonTransaction} key={index}>
                      <SkeletonBlock className={s.skeletonTransactionIcon} />
                      <span className={s.skeletonTransactionCopy}>
                        <SkeletonBlock className={s.skeletonTransactionTitle} />
                        <SkeletonBlock className={s.skeletonTransactionMeta} />
                      </span>
                      <SkeletonBlock className={s.skeletonTransactionAmount} />
                    </div>
                  ))}
                </div>
                <SkeletonBlock className={s.skeletonTransactionsButton} />
              </SkeletonCard>
            </div>
          </div>
        </>
      ) : page === "performa-bisnis" ? (
        <SkeletonCard className={s.skeletonLarge}><SkeletonRows count={6} /></SkeletonCard>
      ) : page === "ai-agent-support" ? (
        <>
          <div className={s.skeletonTabs}>{Array.from({ length: 4 }, (_, index) => <SkeletonBlock key={index} />)}</div>
          <div className={s.skeletonTwoColumns}>
            <SkeletonCard className={s.skeletonLarge}><SkeletonRows count={5} /></SkeletonCard>
            <SkeletonCard className={s.skeletonLarge}><SkeletonRows count={4} /></SkeletonCard>
          </div>
        </>
      ) : page === "demand-inventory" ? (
        <>
          <div className={s.skeletonTabs}>{Array.from({ length: 3 }, (_, index) => <SkeletonBlock key={index} />)}</div>
          <SkeletonCard className={s.skeletonLarge}><SkeletonRows count={5} /></SkeletonCard>
        </>
      ) : (
        <SkeletonCard className={s.skeletonLarge}><SkeletonRows count={4} /></SkeletonCard>
      )}
    </div>
  );
}

function Brand() {
  const featureIcons = [<ClipboardCheck key="qc" />, <Package key="stok" />, <Sparkles key="asisten" />];
  return (
    <aside className={s.brand}>
      <h2>{authCopy.pitch}<br />tanpa <i className="serif">{authCopy.accent}</i></h2>
      <p>{authCopy.description}</p>
      <div className={s.features}>
        {authCopy.features.map(([title, description], index) => (
          <div className={s.feature} key={title}>
            <span>{featureIcons[index]}</span>
            <div><strong>{title}</strong><small>{description}</small></div>
          </div>
        ))}
      </div>
    </aside>
  );
}

function AuthLayout({ children }: { children: ReactNode }) {
  return (
    <div className={s.authPage}>
      <div className={`${s.authBackground} ${s.authBackgroundLight}`} style={{ backgroundImage: `url("${authDoodleLight}")` }} aria-hidden="true" />
      <div className={`${s.authBackground} ${s.authBackgroundDark}`} style={{ backgroundImage: `url("${authDoodleDark}")` }} aria-hidden="true" />
      <header className={s.authTop}><Logo /><Theme /></header>
      <main className={s.authCenter}><section className={s.authCard}>{children}</section></main>
      <footer className={s.authFooter}>{"\u00a9"} 2026 Software Kita Apa .namanya</footer>
    </div>
  );
}

function LoginFlow() {
  const navigate = useNavigate();
  const location = useLocation();
  const auth = useAuth();
  const [email, setEmail] = useState(() => {
    const state = location.state as { email?: string } | null;
    return state?.email ?? "";
  });
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [formError, setFormError] = useState("");
  const [isSubmitting, setIsSubmitting] = useState(false);
  const [remember, setRemember] = useState(false);
  const state = location.state as { from?: { pathname?: string } } | null;

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setFormError("");
    setIsSubmitting(true);
    try {
      await signIn(email.trim(), password);
      navigate(state?.from?.pathname ?? "/dashboard", { replace: true });
    } catch (error) {
      setFormError(getApiErrorMessage(error));
    } finally {
      setIsSubmitting(false);
    }
  }

  return (
    <AuthLayout>
      <div className={s.loginForm}>
        <h1 className={s.authHeading}>Selamat datang <i className="serif">kembali</i></h1>
        <form onSubmit={submit}>
          <label className={s.authField} htmlFor="login-email">
            <b>Email</b>
            <span className={`${s.authInput} ${formError ? s.authInvalid : ""}`}>
              <Mail aria-hidden="true" />
              <input
                id="login-email"
                name="email"
                type="email"
                autoComplete="email"
                placeholder="nama@contoh.id"
                value={email}
                aria-invalid={Boolean(formError) || undefined}
                required
                onChange={(event) => { setEmail(event.target.value); setFormError(""); }}
              />
            </span>
          </label>
          <label className={s.authField} htmlFor="login-password">
            <b>Kata sandi</b>
            <span className={`${s.authInput} ${formError ? s.authInvalid : ""}`}>
              <Lock aria-hidden="true" />
              <input
                id="login-password"
                name="password"
                type={showPassword ? "text" : "password"}
                autoComplete="current-password"
                placeholder="Masukkan kata sandi"
                value={password}
                aria-invalid={Boolean(formError) || undefined}
                required
                onChange={(event) => { setPassword(event.target.value); setFormError(""); }}
              />
              <button
                type="button"
                aria-label={showPassword ? "Sembunyikan kata sandi" : "Tampilkan kata sandi"}
                aria-pressed={showPassword}
                onClick={() => setShowPassword(!showPassword)}
              >
                {showPassword ? <EyeOff aria-hidden="true" /> : <Eye aria-hidden="true" />}
              </button>
            </span>
          </label>
          {formError && <p className={s.loginError} role="alert"><CircleAlert size={16} aria-hidden="true" />{formError}</p>}
          <div className={s.options}>
            <label className={s.remember}><input type="checkbox" checked={remember} onChange={(event) => setRemember(event.target.checked)} />Ingat saya</label>
          </div>
          <button
            type="submit"
            className={`${s.authSubmit} flex items-center justify-center`}
            disabled={isSubmitting || auth.status === "loading"}
          >
            {auth.status === "loading" ? "Memulihkan sesi..." : isSubmitting ? "Memeriksa..." : "Masuk"}
          </button>
        </form>
        <div className={s.authSwitch}>Belum punya akun? <Link to="/register">Buat Akun Toko</Link></div>
      </div>
    </AuthLayout>
  );
}

type RegistrationStep = 1 | 2 | 3;

function getPasswordStrength(password: string) {
  return Number(password.length >= 8)
    + Number(/[A-Z]/.test(password))
    + Number(/\d/.test(password))
    + Number(/[^A-Za-z0-9]/.test(password));
}

function RegisterFlow() {
  const navigate = useNavigate();
  const [step, setStep] = useState<RegistrationStep>(1);
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [fullName, setFullName] = useState("");
  const [storeName, setStoreName] = useState("");
  const [category, setCategory] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [formError, setFormError] = useState("");
  const [profileValidationAttempted, setProfileValidationAttempted] = useState(false);
  const [passwordAttempted, setPasswordAttempted] = useState(false);
  const [passwordShakeKey, setPasswordShakeKey] = useState(0);
  const [isSubmitting, setIsSubmitting] = useState(false);
  const strength = getPasswordStrength(password);
  const strengthText = strength === 0 ? "Belum diisi" : strength === 1 ? "Lemah" : strength === 2 ? "Cukup" : "Kuat";
  const passwordRules = [
    { label: "Minimal 8 karakter", valid: password.length >= 8 },
    { label: "Satu huruf kapital", valid: /[A-Z]/.test(password) },
    { label: "Satu angka", valid: /\d/.test(password) },
    { label: "Satu karakter khusus", valid: /[^A-Za-z0-9]/.test(password) },
  ];
  const allPasswordRulesMet = passwordRules.every((rule) => rule.valid);
  const unmetPasswordRules = passwordRules.filter((rule) => !rule.valid);
  const showPasswordWarning = passwordAttempted && !allPasswordRulesMet;

  function updateStep(nextStep: RegistrationStep) {
    setFormError("");
    setProfileValidationAttempted(false);
    setPasswordAttempted(false);
    setStep(nextStep);
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setFormError("");

    if (step === 1) {
      const normalizedEmail = email.trim();
      if (!/^[^\s@]+@[^\s@]+\.[^\s@]{2,}$/.test(normalizedEmail)) {
        setFormError("Masukkan alamat email yang valid.");
        return;
      }
      setEmail(normalizedEmail);
      setStep(2);
      return;
    }

    if (step === 2) {
      setPasswordAttempted(true);
      if (!passwordRules.every((rule) => rule.valid)) {
        setPasswordShakeKey((key) => key + 1);
        return;
      }
      setStep(3);
      return;
    }

    if (!fullName.trim() || fullName.trim().length > 120 || !storeName.trim() || !category) {
      setProfileValidationAttempted(true);
      setFormError("Lengkapi nama pemilik, nama toko, dan kategori toko.");
      return;
    }

    setIsSubmitting(true);
    try {
      await register({ fullName: fullName.trim(), email: email.trim(), password });
      await signIn(email.trim(), password);
      navigate("/dashboard", { replace: true });
    } catch (error) {
      setFormError(getApiErrorMessage(error));
    } finally {
      setIsSubmitting(false);
    }
  }

  return (
    <AuthLayout>
      <div className={s.authForm}>
        <div className={s.registerStepTop}>
          {step === 1 ? (
            <Link to="/login" className={s.registerBack}><ArrowLeft size={15} aria-hidden="true" />Kembali ke halaman masuk</Link>
          ) : (
            <button type="button" className={s.registerBack} onClick={() => updateStep(step === 3 ? 2 : 1)}>
              <ArrowLeft size={15} aria-hidden="true" />Kembali
            </button>
          )}
          <span className={s.stepBadge}>Langkah {step} dari 3</span>
        </div>
        <div
          className={s.registerProgress}
          role="progressbar"
          aria-label="Progres pendaftaran"
          aria-valuemin={1}
          aria-valuemax={3}
          aria-valuenow={step}
          aria-valuetext={`Langkah ${step} dari 3`}
        >
          {[1, 2, 3].map((segment) => (
            <span className={segment <= step ? s.registerProgressActive : s.registerProgressSegment} key={segment} />
          ))}
        </div>
        <h1 className={s.registerHeading}>
          {step === 1 ? <>Buat akun <i className="serif">toko anda</i></> : step === 2 ? <>Amankan <i className="serif">akunmu</i></> : <>Lengkapi profil <i className="serif">toko</i></>}
        </h1>
        <p className={s.registerDescription}>
          {step === 1 ? "Masukkan email aktif kamu untuk mulai." : step === 2 ? "Buat kata sandi minimal 8 karakter." : "Satu langkah lagi sebelum dashboard siap."}
        </p>
        <form onSubmit={submit} noValidate>
          {step === 1 && (
            <div className={s.registerField}>
              <label htmlFor="register-email">Email</label>
              <div className={`${s.authInput} ${formError ? s.authInvalid : ""}`}>
                <Mail size={18} aria-hidden="true" />
                <input
                  id="register-email"
                  name="email"
                  type="email"
                  autoComplete="email"
                  placeholder="nama@emailkamu.com"
                  value={email}
                  aria-invalid={Boolean(formError) || undefined}
                  aria-describedby={formError ? "register-error" : undefined}
                  required
                  onChange={(event) => {
                    setEmail(event.target.value);
                    setFormError("");
                  }}
                />
              </div>
            </div>
          )}
          {step === 2 && (
            <div className={s.registerField}>
              <label htmlFor="register-password">Password</label>
              <div className={s.authInput}>
                <Lock size={18} aria-hidden="true" />
                <input
                  id="register-password"
                  name="new-password"
                  type={showPassword ? "text" : "password"}
                  autoComplete="new-password"
                  placeholder="Masukkan kata sandi"
                  value={password}
                  aria-invalid={passwordAttempted && !passwordRules.every((rule) => rule.valid) || undefined}
                  aria-describedby="register-password-hint"
                  required
                  onChange={(event) => {
                    setPassword(event.target.value);
                    setFormError("");
                    setPasswordAttempted(false);
                  }}
                />
                <button
                  type="button"
                  className={s.passwordVisibility}
                  aria-label={showPassword ? "Sembunyikan password" : "Tampilkan password"}
                  aria-pressed={showPassword}
                  onClick={() => setShowPassword(!showPassword)}
                >
                  {showPassword ? <EyeOff size={17} aria-hidden="true" /> : <Eye size={17} aria-hidden="true" />}
                </button>
              </div>
              <div className={s.passwordStrength} role="meter" aria-label="Kekuatan kata sandi" aria-valuemin={0} aria-valuemax={4} aria-valuenow={strength} aria-valuetext={strengthText} data-strength={strength}>
                {passwordRules.map((rule, index) => {
                  const indicatorState = index < strength
                    ? "valid"
                    : passwordAttempted && !allPasswordRulesMet
                      ? "invalid"
                      : "empty";
                  return <span className={s.passwordStrengthSegment} data-state={indicatorState} key={rule.label} />;
                })}
              </div>
              {showPasswordWarning && <p key={`password-warning-${passwordShakeKey}`} className={`${s.passwordWarning} ${passwordShakeKey > 0 ? s.passwordShake : ""}`} role="status" aria-live="polite"><AlertTriangle size={15} strokeWidth={2.2} aria-hidden="true" /><span>Kriteria belum terpenuhi: {unmetPasswordRules.map((rule) => rule.label).join(", ")}.</span></p>}
              <strong className={s.passwordStrengthLabel}>Kata Sandi {strengthText}</strong>
              <div className={s.passwordRules} id="register-password-hint">
                {passwordRules.map((rule) => {
                  const failed = (password.length > 0 || passwordAttempted) && !rule.valid;
                  return <div className={s.passwordRule} data-failed={failed} key={rule.label}><span className={s.ruleBox}><span className={s.ruleSymbol}>{rule.valid && <Check size={12} strokeWidth={3} />}</span></span><span>{rule.label}</span></div>;
                })}
              </div>
            </div>
          )}
          {step === 3 && (
            <div className={s.registerField}>
              <label htmlFor="register-full-name">Nama lengkap pemilik</label>
              <div className={`${s.authInput} ${profileValidationAttempted && !fullName.trim() ? s.authInvalid : ""}`}>
                <User size={18} aria-hidden="true" />
                <input
                  id="register-full-name"
                  name="fullName"
                  type="text"
                  autoComplete="name"
                  placeholder="Nama lengkap pemilik"
                  value={fullName}
                  maxLength={120}
                  aria-invalid={profileValidationAttempted && (!fullName.trim() || fullName.trim().length > 120) || undefined}
                  aria-describedby={profileValidationAttempted ? "register-error" : undefined}
                  required
                  onChange={(event) => {
                    setFullName(event.target.value);
                    setFormError("");
                    setProfileValidationAttempted(false);
                  }}
                />
              </div>
              <label htmlFor="register-store-name">Nama toko</label>
              <div className={`${s.authInput} ${profileValidationAttempted && !storeName.trim() ? s.authInvalid : ""}`}>
                <Store size={18} aria-hidden="true" />
                <input id="register-store-name" name="storeName" autoComplete="organization" placeholder="Nama toko" value={storeName} maxLength={120} required onChange={(event) => { setStoreName(event.target.value); setFormError(""); }} />
              </div>
              <label htmlFor="register-category">Kategori toko</label>
              <div className={`${s.authInput} ${profileValidationAttempted && !category ? s.authInvalid : ""}`}>
                <Package size={18} aria-hidden="true" />
                <select id="register-category" value={category} required onChange={(event) => { setCategory(event.target.value); setFormError(""); }}>
                  <option value="">Pilih kategori toko</option><option value="sawit">sawit</option><option value="sembako">Sembako</option><option value="retail">Retail</option><option value="lainnya">Lainnya</option>
                </select>
              </div>
            </div>
          )}
          {formError && <p className={`${s.error} ${s.registerError}`} id="register-error" role="alert"><CircleAlert size={16} aria-hidden="true" />{formError}</p>}
          <button
            key={step === 2 ? `register-step-2-${passwordShakeKey}` : "register-submit"}
            type="submit"
            className={`${s.authSubmit} ${step === 2 && passwordShakeKey > 0 ? s.passwordShake : ""} flex items-center justify-center`}
            aria-disabled={step === 2 && !allPasswordRulesMet}
            disabled={isSubmitting}
          >
            {isSubmitting ? "Membuat akun..." : step === 3 ? "Buat Akun Toko" : "Lanjut"}
          </button>
        </form>
        {step === 1 && (
          <div className={s.authSwitch}>Sudah punya akun? <Link to="/login">Masuk</Link></div>
        )}
      </div>
    </AuthLayout>
  );
}

function Auth({ mode }: { mode: "login" | "register" }) {
  return mode === "login" ? <LoginFlow /> : <RegisterFlow />;
}

function AuthRoute({ mode }: { mode: "login" | "register" }) {
  const auth = useAuth();
  const location = useLocation();
  const state = location.state as { from?: { pathname?: string } } | null;
  if (auth.status === "loading") {
    return <main className={s.authLoading} role="status">Memulihkan sesi...</main>;
  }
  if (auth.status === "authenticated") {
    return <Navigate to={state?.from?.pathname ?? "/dashboard"} replace />;
  }
  return <Auth mode={mode} />;
}

const navigation = [
  ["Dashboard", "/dashboard", Store],
  ["Performa Bisnis", "/performa-bisnis", ChartNoAxesColumn],
  ["Inspeksi QC", "/inspeksi-qc", ClipboardCheck],
  ["Demand & Inventory", "/demand-inventory", Package],
  ["Pesanan", "/pesanan", ShoppingBag],
] as const;

function AppShell({ children }: { children: ReactNode }) {
  const navigate = useNavigate();
  const location = useLocation();
  const auth = useAuth();
  const [drawer, setDrawer] = useState(false);
  const [mobile, setMobile] = useState(false);
  const [collapsed, setCollapsed] = useState(false);
  const [readyPath, setReadyPath] = useState<string | null>(null);
  const [logoutError, setLogoutError] = useState("");
  const [isLoggingOut, setIsLoggingOut] = useState(false);
  const pagePending = readyPath !== location.pathname;
  const menuButton = useRef<HTMLButtonElement>(null);
  const sidebar = useRef<HTMLElement>(null);

  useEffect(() => {
    const path = location.pathname;
    setReadyPath(null);
    const timer = window.setTimeout(() => setReadyPath(path), 450);
    return () => window.clearTimeout(timer);
  }, [location.pathname]);

  useEffect(() => {
    const media = window.matchMedia("(max-width: 900px)");
    const update = () => setMobile(media.matches);
    update();
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);

  useEffect(() => {
    sidebar.current?.toggleAttribute("inert", mobile && !drawer);
  }, [drawer, mobile]);

  useEffect(() => {
    if (!drawer || !mobile) return;
    sidebar.current?.querySelector<HTMLElement>("a")?.focus();
    function closeOnEscape(event: KeyboardEvent) {
      if (event.key === "Escape") {
        setDrawer(false);
        menuButton.current?.focus();
      }
    }
    window.addEventListener("keydown", closeOnEscape);
    return () => window.removeEventListener("keydown", closeOnEscape);
  }, [drawer, mobile]);

  async function logOut() {
    setLogoutError("");
    setIsLoggingOut(true);
    try {
      await signOut();
      navigate("/login", { replace: true });
    } catch (error) {
      setLogoutError(getApiErrorMessage(error));
    } finally {
      setIsLoggingOut(false);
    }
  }

  return (
    <div className={`${s.shell} ${collapsed ? s.collapsed : ""}`}>
      <button className={s.scrim} hidden={!drawer} onClick={() => setDrawer(false)} aria-label="Tutup menu navigasi" />
      <aside
        ref={sidebar}
        id="main-navigation"
        className={`${s.sidebar} ${drawer ? s.open : ""}`}
        aria-hidden={mobile && !drawer}
      >
        <div className={s.sidebarHeader}>
          <div className={s.sidebarLogo}><Logo /></div>
          <button
            type="button"
            className={s.sidebarToggle}
            aria-label={mobile ? "Tutup menu navigasi" : collapsed ? "Perluas menu navigasi" : "Ciutkan menu navigasi"}
            aria-controls="main-navigation"
            aria-expanded={mobile ? drawer : !collapsed}
            title={mobile ? "Tutup menu navigasi" : collapsed ? "Perluas menu navigasi" : "Ciutkan menu navigasi"}
            onClick={() => mobile ? setDrawer(false) : setCollapsed(!collapsed)}
          >
            {mobile ? <X size={20} aria-hidden="true" /> : <Menu size={20} aria-hidden="true" />}
          </button>
        </div>
        <small className={s.menuLabel}>NAVIGASI</small>
        <nav aria-label="Navigasi utama">
          {navigation.map(([label, path, Icon]) => (
            <NavLink
              end={path === "/dashboard"}
              to={path}
              key={path}
              aria-label={label}
              title={collapsed && !mobile ? label : undefined}
              onClick={() => setDrawer(false)}
              className={({ isActive }) => isActive ? s.active : s.navLink}
            >
              <Icon size={21} aria-hidden="true" /><span className={s.navText}>{label}</span>
            </NavLink>
          ))}
        </nav>
        <div className={s.user}>
          <b aria-hidden="true">{auth.user?.fullName.charAt(0).toUpperCase() ?? "?"}</b>
          <span className={s.userIdentity}>
            <strong>{auth.user?.fullName}</strong>
            <small>{auth.user?.email}</small>
            <small>{auth.user?.platformRole === "admin" ? "Admin" : "Pengguna"}</small>
          </span>
          <button
            type="button"
            className={s.switchAccount}
            aria-label="Keluar dari akun"
            onClick={logOut}
            disabled={isLoggingOut}
          >
            <LogOut size={15} aria-hidden="true" />
            <span className={s.logoutLabel}>{isLoggingOut ? "Keluar..." : "Keluar"}</span>
          </button>
        </div>
        {logoutError && <p className={s.logoutError} role="alert">{logoutError}</p>}
      </aside>
      <main className={s.main}>
        <div className={s.mobileHead}>
          <button
            ref={menuButton}
            type="button"
            aria-label="Buka menu"
            aria-controls="main-navigation"
            aria-expanded={drawer}
            onClick={() => setDrawer(true)}
          >
            <Menu aria-hidden="true" />
          </button>
          <Logo />
          {location.pathname !== "/dashboard" && location.pathname !== "/pesanan" && <Theme />}
        </div>
        {pagePending && <PageSkeleton path={location.pathname} />}
        <div
          className={pagePending ? s.hiddenContent : ""}
          aria-hidden={pagePending}
        >
          {!pagePending && children}
        </div>
        {location.pathname !== "/dashboard" && location.pathname !== "/pesanan" && <Theme className={s.desktopTheme} />}
      </main>
    </div>
  );
}

function Forgot() {
  return (
    <div className={s.auth}>
      <Brand />
      <section className={s.authCard}>
        <header className={s.authHead}><Logo /><Theme /></header>
        <div className={s.coming}>
          <span>SEGERA HADIR</span>
          <h1>Halaman lupa kata sandi</h1>
          <Link to="/login">Kembali ke halaman masuk</Link>
        </div>
      </section>
    </div>
  );
}

function ComingSoon() {
  return <AppShell><div className={s.coming}><span>SEGERA HADIR</span><h1>Halaman segera hadir</h1><Link to="/dashboard">Kembali ke Dashboard</Link></div></AppShell>;
}

function PageSuspense({ children }: { children: ReactNode }) {
  const location = useLocation();
  return <Suspense fallback={<PageSkeleton path={location.pathname} />}>{children}</Suspense>;
}

class PageBoundary extends Component<{ children: ReactNode }, { hasError: boolean }> {
  state = { hasError: false };

  static getDerivedStateFromError() {
    return { hasError: true };
  }

  componentDidCatch(error: Error, _info: ErrorInfo) {
    console.error("Halaman bisnis gagal dimuat.", error);
  }

  render() {
    if (this.state.hasError) {
      return (
        <div className={s.coming} role="alert">
          <h1>Halaman gagal dimuat</h1>
          <p>Periksa koneksi lalu muat ulang halaman.</p>
          <button type="button" className={s.submit} onClick={() => window.location.reload()}>Muat ulang</button>
          <p><Link to="/dashboard">Kembali ke Dashboard</Link></p>
        </div>
      );
    }
    return this.props.children;
  }
}

function NotFound() {
  return <main className={s.coming}><h1>Halaman tidak ditemukan</h1><Link to="/dashboard">Ke Dashboard</Link></main>;
}

function RequireAuth({ children }: { children: ReactNode }) {
  const auth = useAuth();
  const location = useLocation();

  if (auth.status === "loading") {
    return <main className={s.authLoading} role="status">Memulihkan sesi...</main>;
  }
  if (auth.status !== "authenticated") {
    return <Navigate to="/login" replace state={{ from: location }} />;
  }
  return children;
}

export default function App() {
  return (
    <BrowserRouter future={{ v7_startTransition: true, v7_relativeSplatPath: true }}>
      <AuthProvider>
        <Routes>
          <Route path="/" element={<LandingPage />} />
          <Route path="/login" element={<AuthRoute mode="login" />} />
          <Route path="/register" element={<AuthRoute mode="register" />} />
          <Route path="/lupa-password" element={<Forgot />} />
          <Route path="/dashboard" element={<RequireAuth><AppShell><PageBoundary><PageSuspense><DashboardPage themeControl={<Theme />} /></PageSuspense></PageBoundary></AppShell></RequireAuth>} />
          <Route path="/performa-bisnis" element={<RequireAuth><AppShell><PageBoundary><PageSuspense><BusinessPerformancePage /></PageSuspense></PageBoundary></AppShell></RequireAuth>} />
          <Route path="/ai-agent-support" element={<RequireAuth><AppShell><PageBoundary><PageSuspense><DecisionSimulatorPage /></PageSuspense></PageBoundary></AppShell></RequireAuth>} />
          <Route path="/inspeksi-qc" element={<RequireAuth><ComingSoon /></RequireAuth>} />
          <Route path="/demand-inventory" element={<RequireAuth><AppShell><PageBoundary><PageSuspense><InventoryPage /></PageSuspense></PageBoundary></AppShell></RequireAuth>} />
          <Route path="/pesanan" element={<RequireAuth><AppShell><PageBoundary><PageSuspense><OrdersPage themeControl={<Theme />} /></PageSuspense></PageBoundary></AppShell></RequireAuth>} />
          <Route path="/inventori" element={<Navigate to="/demand-inventory" replace />} />
          <Route path="/asisten-ai" element={<Navigate to="/ai-agent-support" replace />} />
          <Route path="/produk" element={<RequireAuth><ComingSoon /></RequireAuth>} />
          <Route path="/sop-qc" element={<RequireAuth><ComingSoon /></RequireAuth>} />
          <Route path="*" element={<NotFound />} />
        </Routes>
      </AuthProvider>
    </BrowserRouter>
  );
}
