import { useEffect, useState, type CSSProperties } from "react";
import { Link } from "react-router-dom";
import { ArrowRight, Menu, X } from "lucide-react";
import styles from "./LandingPage.module.css";

const assets = "/landing/";
const landingContainer = "mx-auto w-full max-w-7xl px-4 sm:px-6 lg:px-8";

function DecorativeCircles({ tone, count = 4 }: { tone: "light" | "dark"; count?: number }) {
  const [circles] = useState(() => {
    const anchors = [[-8, 4, 18], [12, 69, 88], [54, 14, 32], [66, 70, 90]];
    return anchors.slice(0, count).map(([top, left, right], index) => ({
      top: top + Math.random() * 18,
      left: left + Math.random() * (right - left),
      size: 220 + Math.round(Math.random() * 200),
      depth: 22 + Math.round(Math.random() * 24),
      delay: index * 100,
    }));
  });
  return <div className={styles.decorCircleLayer} aria-hidden="true">
    {circles.map((circle, index) => <span key={index} className={styles.decorCircleParallax} data-parallax={circle.depth} style={{ top: `${circle.top}%`, left: `${circle.left}%`, "--circle-size": `${circle.size}px` } as CSSProperties}>
      <span className={styles.decorCircleVisual} data-circle-reveal data-delay={circle.delay} style={{ transitionDelay: `${circle.delay}ms`, backgroundColor: tone === "light" ? "rgba(0, 0, 0, 0.05)" : "rgba(255, 255, 255, 0.05)" }} />
    </span>)}
  </div>;
}

function Brand({ footer = false }: { footer?: boolean }) {
  return (
    <span className={`${styles.brand} ${footer ? styles.footerBrand : ""}`}>
      <span className={styles.brandIcon}><img src={`${assets}${footer ? "106-404-78f580642c80ce77.svg" : "106-2-2c2827690a637084.svg"}`} alt="" /></span>
      <strong>Software Kita Apa</strong><span className={styles.suffix}>.namanya</span>
    </span>
  );
}

function ThemeButtons() {
  const [dark, setDark] = useState(document.documentElement.dataset.theme === "dark");
  function toggle() {
    const next = dark ? "light" : "dark";
    document.documentElement.dataset.theme = next;
    localStorage.setItem("theme", next);
    setDark(!dark);
  }
  return <div className={styles.themeButtons}>
    <button aria-label={dark ? "Gunakan tema terang" : "Gunakan tema gelap"} onClick={toggle}><img src={`${assets}106-404-7a0725bdb751f25c.svg`} alt="" /></button>
    <span aria-hidden="true"><img src={`${assets}106-404-5bb35998242d7b27.svg`} alt="" /></span>
  </div>;
}

function Navbar() {
  const [mobileOpen, setMobileOpen] = useState(false);
  const [scrolled, setScrolled] = useState(false);
  useEffect(() => {
    const header = document.querySelector<HTMLElement>(`.${styles.header}`);
    const update = () => setScrolled(window.scrollY > (header?.offsetHeight ?? 73));
    update();
    window.addEventListener("scroll", update, { passive: true });
    return () => window.removeEventListener("scroll", update);
  }, []);
  return <header className={`${styles.header} ${scrolled ? styles.headerScrolled : ""}`}>
    <nav className={styles.nav} aria-label="Navigasi utama">
      <div className={`${styles.navInner} ${landingContainer}`}>
        <a className={styles.logoLink} href="#beranda" aria-label="Software Kita Apa, kembali ke atas" onClick={() => setMobileOpen(false)}><Brand /></a>
        <div className={styles.navMenu} data-open={mobileOpen} onClick={event => { if ((event.target as HTMLElement).closest('a[href^="#"]')) setMobileOpen(false); }}>
          <div className={styles.navLinks}><a href="#fitur">Fitur</a><a href="#cara-kerja">Cara Kerja</a><a href="#preview">Preview</a></div>
          <div className={styles.navActions}><Link to="/login">Masuk</Link><Link className={styles.navCta} to="/register">Daftar</Link></div>
        </div>
        <button className={styles.menuToggle} aria-label={mobileOpen ? "Tutup menu" : "Buka menu"} aria-expanded={mobileOpen} onClick={() => setMobileOpen(!mobileOpen)}>{mobileOpen ? <X size={21} /> : <Menu size={21} />}</button>
      </div>
    </nav>
  </header>;
}

function DashboardPreview() {
  return <div className={styles.previewWrap} id="preview" aria-label="Preview dashboard Software Kita Apa">
    <CircleDecoration className={styles.dashboardGlow} depth={24} />
    <div className={styles.dashboardParallax} data-parallax="38">
      <div className={styles.dashboardFloat}>
        <div className={styles.dashboard}>
          <aside className={styles.dashRail} aria-hidden="true" data-stagger>
            {["106-2-d345f0b5c91b06f8.svg", "106-2-1bb7fd6df43b1872.svg", "106-2-646c0efd98e91677.svg", "106-2-62c52888721baf95.svg", "106-2-e3d9d4a995081c63.svg"].map((icon, i) => <span className={i === 0 ? styles.railActive : ""} key={icon}><img src={`${assets}${icon}`} alt="" /></span>)}
            <span><img src={`${assets}106-2-c983749f46ddb48e.svg`} alt="" /></span>
          </aside>
          <div className={styles.dashContent} data-stagger>
            <div className={styles.dashTop}><img className={styles.notificationIcon} src={`${assets}106-2-b4632fc8cf1aea36.svg`} alt="" /><img src={`${assets}106-2-8fe20a9caec1a40e.png`} alt="Admin" /></div>
            <div className={styles.dashTitle}><strong>Pesanan</strong><span><button><img src={`${assets}106-2-fd32922f22c14729.svg`} alt="" />Filter</button><button>+ Pesanan</button></span></div>
            <div className={styles.stats} data-stagger>
              {[ ["Perlu Dikemas", "18", "106-2-66ad32a457a991f7.svg", "#fef3c7"], ["Perlu Cek QC", "7", "106-2-01ce5845c84e1c3b.svg", "#fef9c3"], ["Stuck / Terlambat", "3", "106-2-79274dcd5b486ce3.svg", "#ffe4e6"], ["Selesai", "142", "106-2-879821869875b367.svg", "#dcfce7"] ].map(([label, value, icon, color]) => <div className={styles.stat} key={label}><span style={{ backgroundColor: color }}><img src={`${assets}${icon}`} alt="" /></span><small>{label}</small><b>{value}</b></div>)}
            </div>
            <div className={styles.alert}><img src={`${assets}106-2-f6cbb252d3beea9a.svg`} alt="" /> AI Assist Alert: 3 Pesanan Stuck &amp; 1 Potensi QC Error</div>
            <div className={styles.orderTable}><div>No. Pesanan</div><div>Pelanggan</div><div>Status</div><div>Action</div><div>#ORD-20261221-04</div><div>Andi Wijaya</div><b>Pass</b><div>•••</div><div>#ORD-20261221-08</div><div>Siti Aminah</div><b>Pass</b><div>•••</div></div>
          </div>
        </div>
      </div>
    </div>
    <span className={`${styles.heroCardReveal} ${styles.floatLeft}`} data-reveal="left" data-delay="0" aria-hidden="true"><span className={styles.heroCardParallax} data-parallax="24"><span className={styles.floatTag} /></span></span>
    <span className={`${styles.heroCardReveal} ${styles.floatRight}`} data-reveal="right" data-delay="100" aria-hidden="true"><span className={styles.heroCardParallax} data-parallax="34"><span className={styles.floatTag} /></span></span>
  </div>;
}

function CircleDecoration({ className, depth = 32, delay = 0 }: { className: string; depth?: number; delay?: number }) {
  return <div className={`${styles.orb} ${className}`} aria-hidden="true"><span className={styles.orbParallax} data-parallax={depth}><span data-circle-reveal data-delay={delay} /></span></div>;
}

function Hero() {
  return <section className={styles.hero} id="beranda">
    <DecorativeCircles tone="dark" />
    <div className={`${styles.heroBody} ${landingContainer}`} data-reveal="right" data-stagger>
      <div className={styles.heroCopy} data-stagger>
        <span className={styles.heroBadge}><img src={`${assets}106-2-99168ba62b2c3538.svg`} alt="" />Solusi Manajemen Toko #1</span>
        <h1>Urus toko,<br />tanpa <em>ribet.</em></h1>
        <p>Kelola barang, pantau stok, dan selesaikan pekerjaan toko Anda dalam satu software.</p>
        <div className={styles.heroButtons}><Link to="/register" className={styles.primaryButton}>Get Started <img src={`${assets}106-2-95cdcf44fc6913cc.svg`} alt="" /></Link><a className={styles.secondaryButton} href="#preview">Lihat Preview</a></div>
        <small className={styles.trust}>Dipercaya oleh ratusan pemilik toko &amp; admin retail</small>
      </div>
      <DashboardPreview />
    </div>
    <svg className={styles.wave} viewBox="0 0 1440 100" preserveAspectRatio="none" aria-hidden="true"><path d="M0 44C180 44 180 8 360 8S540 44 720 44s180 36 360 36 180-36 360-36v56H0z" /></svg>
  </section>;
}

const featureCards = [
  { title: "QC yang Terstruktur", description: "SOP & checklist pemeriksaan terekam otomatis. Setiap pesanan diverifikasi sebelum dikirim untuk menekan tingkat komplain.", icon: "106-193-351803203b69f6d1.svg", ui: "quality" },
  { title: "Stok Selalu Terpantau", description: "Peringatan otomatis sebelum stok habis. Prediksi kebutuhan barang agar operasional tidak pernah terhenti.", icon: "106-193-115627b4a8cba87a.svg", ui: "stock" },
  { title: "AI Assisted, Kamu yang Putuskan", description: "Asisten cerdas, pembantu keinginanmu. Mendeteksi pesanan stuck, kendala pengiriman, dan rekomendasi tindakan secara real-time.", icon: "106-193-61046991ce4b8fed.svg", ui: "assistant" },
];

function FeaturePreview({ type }: { type: string }) {
  if (type === "quality") return <div className={styles.qualityPreview} data-stagger><strong>Checklist Kualitas:</strong>{["Kemasan rapi", "Produk sesuai", "Label pengiriman"].map(label => <span key={label}><img src={`${assets}106-193-373f2190c8561ba6.svg`} alt="" />{label}</span>)}</div>;
  if (type === "stock") return <div className={styles.stockPreview} data-stagger><strong><img src={`${assets}106-193-78426e6df7b8e4b8.svg`} alt="" /> Stok Menipis: 4 item</strong><div><i /></div><span>Pesan Ulang Otomatis</span></div>;
  return <div className={styles.aiPreview} data-stagger><strong><img src={`${assets}106-193-270621527ffb7870.svg`} alt="" /> AI Alert:</strong><span>3 Pesanan tertahan &gt;24 jam.</span><hr /><b>Saran: Prioritaskan pengemasan.</b></div>;
}

function Features() {
  return <section className={styles.features} id="fitur">
    <DecorativeCircles tone="light" />
    <div className={styles.sectionHeading} data-reveal="left" data-stagger><span className={styles.eyebrow}>FITUR UTAMA</span><h2>Semua yang tokomu butuhkan<br className={styles.desktopBreak} /> dalam satu dashboard</h2><p>Sistem cerdas yang dirancang untuk mempercepat operasional,<br className={styles.desktopBreak} /> memantau persediaan, dan menjaga kualitas setiap pesanan.</p></div>
    <div className={styles.featureList}>{featureCards.map((card, i) => <article className={styles.featureCard} key={card.title} data-reveal={i % 2 ? "left" : "right"} data-stagger>
      <CircleDecoration className={styles.featureGlow} depth={22} delay={i * 100} />
      <FeaturePreview type={card.ui} />
      <div className={`${styles.featureCopy} ${i === 1 ? styles.featureCopyFirst : ""}`} data-stagger><span className={styles.featureIconSlot}><span className={styles.featureIcon} data-circle-reveal data-delay={i * 100}><img src={`${assets}${card.icon}`} alt="" /></span></span><h3>{card.title}</h3><p>{card.description}</p></div>
    </article>)}</div>
  </section>;
}

function SignupCard() {
  const [email, setEmail] = useState("");
  return <div className={styles.signupCard} data-stagger>
    <div><strong>Buat akun <u>toko anda</u></strong><small>Langkah 1 dari 3</small></div>
    <label htmlFor="landing-email">Email</label><span className={styles.emailField}><img src={`${assets}106-283-ac3c73f10121c157.svg`} alt="" /><input id="landing-email" type="email" placeholder="nama@emailkamu.com" value={email} onChange={event => setEmail(event.target.value)} /></span>
    <Link to="/register" state={{ email }} className={styles.continueButton}>Lanjut</Link>
    <small className={styles.already}>Sudah punya akun? <Link to="/login">Masuk</Link></small>
  </div>;
}

function QualityCard() {
  return <div className={styles.qualityStep} data-stagger><strong>Verifikasi Kualitas: <img src={`${assets}106-283-673671155489bdbc.svg`} alt="" /></strong>{["Kemasan OK", "Label Pengiriman Sesuai", "Item Valid"].map(label => <span key={label}><img src={`${assets}106-283-8e3f31687b5c1332.svg`} alt="" />{label}</span>)}<b>Status: Siap Kirim (QC Passed)</b></div>;
}

function AiCard() {
  return <div className={styles.aiStep} data-stagger><strong><img src={`${assets}106-283-1e90be1a295872df.svg`} alt="" /> AI Assist Alert: 3 Pesanan Stuck &amp; 1 QC Error</strong><span>3 pesanan &gt;24 jam belum dikemas</span><span>1 pesanan perlu cek ulang QC</span><div data-stagger><small>Filter Pesanan Stuck</small><small>Saran Tindakan AI</small></div></div>;
}

function Steps() {
  return <section className={styles.steps} id="cara-kerja">
    <DecorativeCircles tone="light" />
    <div className={styles.stepsHeading} data-reveal="left" data-stagger><div data-stagger><span className={styles.eyebrow}>CARA KERJA</span><h2>3 Langkah Mudah<br />Urus Toko Tanpa Ribet</h2></div><p>Sistem praktis yang dirancang agar operasional tokomu berjalan otomatis sejak hari pertama tanpa setup yang rumit.</p></div>
    <div className={styles.stepList}>
      <article className={styles.stepRow} data-reveal="right" data-stagger><CircleDecoration className={styles.stepGlow} depth={18} /><strong className={styles.stepNumberSlot}><span className={styles.stepNumber} data-circle-reveal data-delay="0">01</span></strong><div className={styles.stepTitle} data-stagger><span>Mulai Cepat</span><h3>Buat Akun Toko Anda</h3></div><div className={styles.stepDetails} data-stagger><p>Daftar dengan cepat menggunakan email untuk mulai mengelola operasional toko Anda.</p><SignupCard /></div></article>
      <article className={styles.stepRow} data-reveal="left" data-stagger><CircleDecoration className={styles.stepGlow} depth={18} delay={100} /><strong className={styles.stepNumberSlot}><span className={styles.stepNumber} data-circle-reveal data-delay="100">02</span></strong><div className={styles.stepTitle} data-stagger><span>Proses Otomatis</span><h3>Proses &amp; Cek QC</h3></div><div className={styles.stepDetails} data-stagger><p>Setiap pesanan masuk langsung divalidasi dengan SOP &amp; checklist pemeriksaan otomatis sebelum dikirim.</p><QualityCard /></div></article>
      <article className={styles.stepRow} data-reveal="right" data-stagger><CircleDecoration className={styles.stepGlow} depth={18} delay={200} /><strong className={styles.stepNumberSlot}><span className={styles.stepNumber} data-circle-reveal data-delay="200">03</span></strong><div className={styles.stepTitle} data-stagger><span>Pantau Real-time</span><h3>Pantau &amp; Ambil Keputusan</h3></div><div className={styles.stepDetails} data-stagger><p>Dashboard memantau pesanan stuck dan stok menipis secara real-time, dibantu asisten AI yang cerdas.</p><AiCard /></div></article>
    </div>
    <a className={styles.helpLink} href="#cta" data-reveal="left">Butuh bantuan setup? Tim kami siap pandu via live demo <ArrowRight size={16} /></a>
  </section>;
}

function CallToAction() {
  return <section className={styles.ctaSection} id="cta">
    <DecorativeCircles tone="light" />
    <div className={styles.ctaCard} data-reveal="right" data-stagger>
      <CircleDecoration className={styles.ctaGlow} depth={32} />
      <div className={`${styles.ctaPill} ${styles.pillTop}`}><img src={`${assets}106-404-a7659fa8968b4603.svg`} alt="" />QC Otomatis</div>
      <div className={`${styles.ctaPill} ${styles.pillBottomLeft}`}><img src={`${assets}106-404-1633c49718fd1a7d.svg`} alt="" />Pantau Stok Real-time</div>
      <div className={`${styles.ctaPill} ${styles.pillBottomRight}`}><img src={`${assets}106-404-1633c49718fd1a7d.svg`} alt="" />Asisten AI Terintegrasi</div>
      <div className={styles.ctaCopy} data-stagger><span>MULAI HARI INI</span><h2>Siap rapikan operasional<br />tokomu <em>tanpa ribet.</em></h2><p>Bergabung bersama ratusan admin &amp; pemilik toko yang beralih ke<br className={styles.desktopBreak} /> manajemen otomatis. Tidak perlu setup rumit.</p><Link to="/register" className={styles.ctaButton}>Mulai Sekarang — Get Started <img src={`${assets}106-404-840385c4bab67fd0.svg`} alt="" /></Link><small>Mulai gratis sekarang • Tanpa kartu kredit • Setup 2 menit</small></div>
    </div>
  </section>;
}

function Footer() {
  return <footer className={styles.footer}>
    <DecorativeCircles tone="dark" count={3} />
    <div className={styles.footerTop} data-reveal="left" data-stagger><a href="#beranda" className={styles.logoLink} aria-label="Software Kita Apa, kembali ke atas"><Brand footer /></a><div className={styles.footerGroup} data-stagger><strong>Produk</strong><a href="#fitur">Fitur</a><a href="#beranda">Dashboard</a><a href="#fitur">AI Assist</a></div><div className={styles.footerGroup} data-stagger><strong>Perusahaan</strong><a href="#cara-kerja">Tentang Kami</a><a href="#cta">Karir</a></div><div className={styles.footerGroup} data-stagger><strong>Bantuan</strong><a href="#cta">Pusat Bantuan</a><a href="#cta">Kontak</a></div><div className={styles.footerRight} data-stagger><ThemeButtons /><Link to="/login">Masuk ke Dashboard</Link></div></div>
    <div className={styles.copyright} data-reveal="right">© 2026 Software Kita Apa.namanya. Hak Cipta Dilindungi.</div>
  </footer>;
}

export default function LandingPage() {
  useEffect(() => {
    const root = document.querySelector<HTMLElement>(`.${styles.landing}`);
    if (!root) return;
    let animationFrame = 0;
    let stopScroll = () => {};
    const cancelScroll = () => stopScroll();
    const handleAnchorClick = (event: MouseEvent) => {
      const anchor = (event.target instanceof Element ? event.target : null)?.closest<HTMLAnchorElement>('a[href^="#"]');
      if (!anchor || !root.contains(anchor)) return;
      const target = document.getElementById(decodeURIComponent(anchor.hash.slice(1)));
      if (!target) return;
      event.preventDefault();
      cancelScroll();
      window.history.pushState(null, "", anchor.hash);
      const header = root.querySelector<HTMLElement>(`.${styles.header}`);
      const from = window.scrollY;
      const to = target.id === "beranda" ? 0 : Math.max(0, target.getBoundingClientRect().top + from - (header?.offsetHeight ?? 0) - 16);
      if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
        window.scrollTo(0, to);
        return;
      }
      const started = performance.now();
      const duration = 1200;
      const onManualInput = () => cancelScroll();
      const onKeyInput = (keyEvent: KeyboardEvent) => {
        if (["ArrowDown", "ArrowUp", "PageDown", "PageUp", "Home", "End", " "].includes(keyEvent.key)) cancelScroll();
      };
      stopScroll = () => {
        if (animationFrame) cancelAnimationFrame(animationFrame);
        animationFrame = 0;
        window.removeEventListener("wheel", onManualInput);
        window.removeEventListener("touchstart", onManualInput);
        window.removeEventListener("pointerdown", onManualInput);
        window.removeEventListener("keydown", onKeyInput);
      };
      window.addEventListener("wheel", onManualInput, { passive: true });
      window.addEventListener("touchstart", onManualInput, { passive: true });
      window.addEventListener("pointerdown", onManualInput);
      window.addEventListener("keydown", onKeyInput);
      const step = (now: number) => {
        const progress = Math.min(1, (now - started) / duration);
        const eased = progress < 0.5 ? 4 * progress ** 3 : 1 - (-2 * progress + 2) ** 3 / 2;
        window.scrollTo(0, from + (to - from) * eased);
        if (progress < 1) animationFrame = requestAnimationFrame(step);
        else cancelScroll();
      };
      animationFrame = requestAnimationFrame(step);
    };
    root.addEventListener("click", handleAnchorClick);
    const reveal = root.querySelectorAll<HTMLElement>("[data-reveal], [data-circle-reveal], [data-stagger]");
    const showAll = () => reveal.forEach(element => element.classList.add("is-visible"));
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches || !("IntersectionObserver" in window)) {
      showAll();
      return () => { cancelScroll(); root.removeEventListener("click", handleAnchorClick); };
    }
    const observer = new IntersectionObserver(entries => {
      entries.forEach(({ target, isIntersecting }) => target.classList.toggle("is-visible", isIntersecting));
    }, { threshold: 0.12 });
    reveal.forEach(element => observer.observe(element));
    const parallax = root.querySelectorAll<HTMLElement>("[data-parallax]");
    let frame = 0;
    const updateParallax = () => {
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        if (window.matchMedia("(max-width: 760px)").matches) return;
        parallax.forEach(element => {
          const bounds = element.getBoundingClientRect();
          const depth = Number(element.dataset.parallax);
          const offset = ((window.innerHeight / 2 - bounds.top - bounds.height / 2) / window.innerHeight) * depth;
          element.style.setProperty("--parallax-y", `${offset.toFixed(1)}px`);
        });
      });
    };
    updateParallax();
    window.addEventListener("scroll", updateParallax, { passive: true });
    window.addEventListener("resize", updateParallax);
    return () => {
      cancelScroll();
      root.removeEventListener("click", handleAnchorClick);
      observer.disconnect();
      window.removeEventListener("scroll", updateParallax);
      window.removeEventListener("resize", updateParallax);
      if (frame) cancelAnimationFrame(frame);
    };
  }, []);
  return <main className={styles.landing}><Navbar /><Hero /><Features /><Steps /><CallToAction /><Footer /></main>;
}
