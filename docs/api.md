# TechLeague API — Kontrak v1

Status: **aktif** (2026-12-18). Implementasi backend wajib mengikuti dokumen ini; perubahan kontrak harus memperbarui dokumen ini dan `progress.md`.
Penyimpanan: PostgreSQL — lihat `backend/migrations/`.

## Konvensi umum
- **Base path**: `/api/v1`. Semua request/response `application/json; charset=utf-8` (kecuali `204`).
- **Field JSON**: `camelCase`. Kolom database `snake_case` (dipetakan di backend).
- **ID**: UUID string. ID tidak valid di path → `400 VALIDATION_ERROR`.
- **Waktu**: ISO 8601 UTC dengan `Z`, mis. `2026-12-18T09:30:00Z`.
- **Uang**: integer rupiah tanpa desimal (`bigint`, mis. `670000`).
- **Isolasi toko**: semua resource terautentikasi dibatasi ke `store_id` milik user. Resource milik toko lain → `404 NOT_FOUND` (bukan `403`, agar tidak membocorkan keberadaan).
- **Body maksimum**: 1 MB → `413 PAYLOAD_TOO_LARGE`. Konten bukan JSON → `400 VALIDATION_ERROR`.
- **Bahasa pesan**: `error.message` dan `error.fields.*` berbahasa Indonesia.

### Autentikasi
- **Jalur Axum aktif** (binary utama): access token JWT HS256 berumur pendek (default **15 menit** via `JWT_TTL_MINUTES`) + refresh session cookie `scm_refresh`; lihat bagian **Endpoint AuthN & User Management (AXUM-06)** di bawah.
- **Jalur legacy server sinkron** (store-scoped, dipertahankan untuk test): register/login mengembalikan token opaque (hanya ditampilkan sekali); server menyimpan hash token di `user_sessions.token_hash`. Masa berlaku token legacy: **30 hari** sejak dibuat. Logout legacy mencabut token (`revoked_at`).
- Password disimpan sebagai hash Argon2id (Axum) atau hash sesuai implementasi legacy, tidak pernah plaintext.

### Format error
```json
{
  "error": {
    "code": "VALIDATION_ERROR",
    "message": "Data yang dikirim belum valid.",
    "fields": { "email": "Format email tidak valid." }
  }
}
```
`fields` opsional, hanya untuk error validasi per-field.

| HTTP | `error.code` | Kapan |
| --- | --- | --- |
| 400 | `VALIDATION_ERROR` | JSON/field/query/path tidak valid |
| 401 | `UNAUTHENTICATED` | Token tidak ada/kedaluwarsa/dicabut |
| 401 | `INVALID_CREDENTIALS` | Login gagal (pesan generik, jangan bocorkan mana yang salah) |
| 403 | `FORBIDDEN` | User tidak berhak atas aksi (mis. bukan `owner`) |
| 404 | `NOT_FOUND` | Resource tidak ada / bukan milik toko user |
| 409 | `CONFLICT` | Duplikat (email, SKU, orderNumber, SOP/inspection terkait) |
| 409 | `INVALID_TRANSITION` | Perubahan status tidak diizinkan |
| 409 | `INSUFFICIENT_STOCK` | Stok tidak cukup saat pengurangan |
| 413 | `PAYLOAD_TOO_LARGE` | Body > 1 MB |
| 415 | `UNSUPPORTED_MEDIA_TYPE` | `Content-Type` bukan JSON pada request ber-body |
| 500 | `INTERNAL_ERROR` | Kesalahan server; detail internal tidak dikirim ke client |

### Pagination
Query list: `page` (default `1`, ≥ 1), `limit` (default `20`, 1–100). Nilai di luar rentang → `400 VALIDATION_ERROR`.
Response list:
```json
{ "data": [/* ... */], "meta": { "page": 1, "limit": 20, "total": 42 } }
```

### CORS
- Origin yang diizinkan berasal dari `ALLOWED_ORIGINS` (dipisah koma, tanpa wildcard/path).
- `APP_ENV=development` (default): default origin Vite dev `http://localhost:5173`, `http://127.0.0.1:5173`; `COOKIE_SECURE` default `false`.
- `APP_ENV=production`: `ALLOWED_ORIGINS` wajib diisi eksplisit, origin localhost/loopback ditolak, dan `COOKIE_SECURE=true` wajib. Konfigurasi development dan production tidak tercampur.
- Preflight `OPTIONS` dari origin terdaftar → `204` dengan `Access-Control-Allow-Origin` persis origin tersebut, `Access-Control-Allow-Credentials: true`, `Access-Control-Allow-Methods`, `Access-Control-Allow-Headers` (termasuk `Authorization`, `Content-Type`), dan `Vary: Origin`. Origin tidak terdaftar → `403` tanpa header allow-origin.
- Jangan `Access-Control-Allow-Origin: *` untuk endpoint ber-auth/rahasia.

### Ringkasan endpoint
| Method | Path | Auth | Ringkasan |
| --- | --- | --- | --- |
| GET | `/health` | – | Health check |
| GET | `/store-categories` | – | Daftar kategori toko |
| POST | `/auth/register` | – | Daftar pemilik + toko |
| POST | `/auth/login` | – | Login |
| POST | `/auth/logout` | ✔ | Cabut token |
| GET | `/auth/me` | ✔ | User + toko saat ini |
| GET | `/dashboard` | ✔ | Statistik ringkas + daftar todo |
| GET | `/products` | ✔ | Daftar produk |
| POST | `/products` | ✔ | Buat produk |
| GET | `/products/{id}` | ✔ | Detail produk |
| PATCH | `/products/{id}` | ✔ | Ubah produk |
| GET | `/inventory` | ✔ | Daftar stok |
| POST | `/inventory/{productId}/movements` | ✔ | Sesuaikan stok |
| GET | `/inventory/{productId}/movements` | ✔ | Riwayat pergerakan stok |
| GET | `/orders` | ✔ | Daftar pesanan |
| POST | `/orders` | ✔ | Buat pesanan |
| GET | `/orders/{id}` | ✔ | Detail pesanan |
| PATCH | `/orders/{id}` | ✔ | Ubah status/pembayaran/catatan |
| GET | `/qc-sops` | ✔ | Daftar SOP QC |
| POST | `/qc-sops` | ✔ | Buat SOP QC |
| GET | `/qc-sops/{id}` | ✔ | Detail SOP QC + item |
| PATCH | `/qc-sops/{id}` | ✔ | Ubah SOP QC |
| GET | `/qc-inspections` | ✔ | Daftar inspeksi QC |
| POST | `/qc-inspections` | ✔ | Mulai inspeksi QC |
| GET | `/qc-inspections/{id}` | ✔ | Detail inspeksi + checklist |
| PATCH | `/qc-inspections/{id}` | ✔ | Isi checklist / selesaikan inspeksi |
| POST | `/qc-inspections/{id}/reinspect` | ✔ | Buat inspeksi ulang dari yang gagal |
| GET | `/stores/{storeId}` | anggota toko | Detail toko + role toko (`owner`/`staff`, AXUM-07/09; non-member `404`) |
| PATCH | `/stores/{storeId}` | owner toko | Ubah nama toko (AXUM-07/09; non-member `404`) |

---

## Health & kategori

### `GET /health` (public)
`200`: `{ "status": "ok" }`. Jika dependensi (DB) tidak siap: `503` `{ "status": "degraded" }`.

### `GET /store-categories` (public)
`200`: `{ "data": [{ "code": "fashion", "name": "Fashion" }, ...] }`, urut `sort_order`.
Kode: `fashion`, `elektronik`, `makanan-minuman`, `kecantikan`, `rumah-tangga`, `lainnya` (seed `0002`).

---

## Auth

Objek `Session` (response register/login):
```json
{
  "token": "<opaque>",
  "expiresAt": "2027-01-17T09:30:00Z",
  "user": { "id": "uuid", "fullName": "Mey", "email": "mey@toko.id", "username": null, "role": "owner" },
  "store": { "id": "uuid", "name": "Toko Mey", "categoryCode": "fashion", "categoryName": "Fashion" }
}
```

### `POST /auth/register` (public)
Request: `{ "fullName", "storeName", "storeCategoryCode", "email", "password" }`
- `fullName`, `storeName`: 1–120 karakter.
- `storeCategoryCode`: harus salah satu kode kategori.
- `email`: format valid, unik (case-insensitive).
- `password`: 8–128 karakter.

`201`: `Session`. Membuat toko + user `role=owner`.
`400 VALIDATION_ERROR` · `409 CONFLICT` (email sudah terdaftar).

### `POST /auth/login` (public)
Request: `{ "identifier", "password" }` — `identifier` = email atau username.
`200`: `Session`. `401 INVALID_CREDENTIALS` (pesan generik, mis. "Email/username atau kata sandi salah.").

### `POST /auth/logout` (auth)
`204` tanpa body. Token saat ini dicabut.

### `GET /auth/me` (auth)
`200`: `{ "user": {...}, "store": {...} }` (bentuk sama seperti `Session` tanpa `token`/`expiresAt`).

---

## Dashboard

### `GET /dashboard` (auth)
`200`:
```json
{
  "stats": {
    "totalProducts": 67,
    "totalStock": 670,
    "activeOrders": 67,
    "revenueToday": 670000
  },
  "todos": [
    {
      "type": "qc_failed",
      "referenceType": "product",
      "referenceId": "uuid",
      "code": "TSK-014",
      "title": "Tas Selempang Kanvas",
      "detail": "TSK-014 · Jahitan dan resleting tidak lolos"
    }
  ]
}
```

Definisi `stats`:
- `totalProducts`: jumlah `products` toko dengan `is_active = true`.
- `totalStock`: jumlah `inventory.quantity` untuk produk aktif.
- `activeOrders`: jumlah `orders` dengan status **bukan** `completed`/`cancelled` (`pending`, `waiting_qc`, `processing`, `shipped`).
- `revenueToday`: jumlah `orders.total_amount` dengan `payment_status = 'paid'` dan `paid_at` pada hari berjalan zona **Asia/Jakarta (UTC+7)**.

Definisi `todos` (maks 20, urut prioritas type seperti di bawah):
1. `qc_failed` — inspeksi terbaru per produk berstatus `failed` dan belum ada inspeksi lanjutan (`previous_inspection_id` menunjuk ke inspeksi itu). `referenceType: "product"`, `referenceId`: id produk, `code`: SKU, `title`: nama produk, `detail`: ringkasan Indonesia memuat kode + catatan/keluhan terakhir.
2. `qc_reinspection` — inspeksi terbaru per produk berstatus `pending`/`in_progress` dan memiliki `previous_inspection_id` (inspeksi ulang yang belum selesai). `referenceType: "product"`, `code`: SKU, `title`: nama produk, `detail`: memuat kode + "perlu diperiksa ulang".
3. `order_waiting_qc` — order `status = 'waiting_qc'`. `referenceType: "order"`, `referenceId`: id order, `code`: `orderNumber`, `title`: `Pesanan #<orderNumber>`, `detail`: `<jumlah item> item · menunggu pemeriksaan QC`.
4. `order_not_processed` — order `status = 'pending'`. `referenceType: "order"`, `code`: `orderNumber`, `title`: `Pesanan #<orderNumber>`, `detail`: `<jumlah item> item · belum mulai diproses`.

---

## Produk

Objek `Product`:
```json
{
  "id": "uuid",
  "sku": "TSK-014",
  "name": "Tas Selempang Kanvas",
  "description": null,
  "price": 149000,
  "isActive": true,
  "stockQuantity": 12,
  "reorderLevel": 5,
  "createdAt": "2026-12-18T09:30:00Z",
  "updatedAt": "2026-12-18T09:30:00Z"
}
```
`stockQuantity` dan `reorderLevel` berasal dari `inventory`.

Aturan: `sku` 2–40 karakter, huruf besar/angka/titik/strip/underscore (`^[A-Z0-9][A-Z0-9._-]{1,39}$`), unik per toko. `price` integer ≥ 0. `name` 1–160 karakter.

### `GET /products` (auth)
Query: `search` (cocok sebagian `sku`/`name`, case-insensitive), `isActive` (`true`|`false`), `page`, `limit`. Urut `createdAt` menurun.
`200`: list `Product`.

### `POST /products` (auth)
Request: `{ "sku", "name", "description"?, "price", "reorderLevel"? }` (`reorderLevel` default `0`).
`201`: `Product`. Membuat baris `inventory` dengan `quantity = 0`.
`400` · `409 CONFLICT` (`sku` sudah ada).

### `GET /products/{id}` (auth)
`200`: `Product`. `404` jika tidak ada/bukan milik toko.

### `PATCH /products/{id}` (auth)
Request: subset `{ "sku"?, "name"?, "description"?, "price"?, "isActive"?, "reorderLevel"? }`. Field yang tidak dikirim tidak berubah; `description: null` mengosongkan.
`200`: `Product`. `400` · `404` · `409 CONFLICT` (SKU duplikat).
Tidak ada `DELETE` di v1; nonaktifkan lewat `isActive: false` (riwayat tetap utuh).

---

## Inventori

Objek `InventoryItem`: `{ "productId", "sku", "name", "quantity", "reorderLevel", "isLow", "isActive", "updatedAt" }` — `isLow = quantity <= reorderLevel`.

### `GET /inventory` (auth)
Query: `lowStock` (`true` → hanya `quantity <= reorder_level`), `isActive` (opsional, filter produk aktif/nonaktif), `page`, `limit`. Semua produk toko ditampilkan kecuali difilter. Urut `quantity` menaik lalu `sku`.
`200`: list `InventoryItem`.

### `POST /inventory/{productId}/movements` (auth)
Request: `{ "delta": -3, "reason": "outbound", "note"? }`
- `delta`: integer ≠ 0. `reason`: `inbound` | `outbound` | `return` | `adjustment` | `other` (`sale` hanya dibuat otomatis oleh order).
- Stok baru = `quantity + delta`; jika < 0 → `409 INSUFFICIENT_STOCK`.
- Nilai `quantity >= 0` tidak boleh dilampaui (stok tidak boleh negatif).

`201`:
```json
{
  "movement": {
    "id": "uuid", "productId": "uuid", "delta": -3, "reason": "outbound",
    "referenceType": null, "referenceId": null, "note": "Barang rusak", "createdAt": "..."
  },
  "quantity": 9
}
```
`400` · `404` · `409 INSUFFICIENT_STOCK`.

### `GET /inventory/{productId}/movements` (auth)
Query: `page`, `limit`. Urut `createdAt` menurun.
`200`: list movement (bentuk sama seperti `movement` di atas) + `meta`.

---

## Pesanan

Status order: `pending` → `waiting_qc` → `processing` → `shipped` → `completed`; `cancelled` dapat dari `pending`/`waiting_qc`/`processing`. Status `completed`/`cancelled` final.
Status pembayaran: `unpaid` → `paid` → `refunded` (`refunded` final).

Objek `Order`:
```json
{
  "id": "uuid",
  "orderNumber": "INV-2067",
  "customerName": "Budi",
  "customerPhone": "08123456789",
  "customerAddress": "Jl. Contoh 1",
  "status": "pending",
  "paymentStatus": "unpaid",
  "totalAmount": 298000,
  "notes": null,
  "paidAt": null,
  "items": [
    { "id": "uuid", "productId": "uuid", "sku": "TSK-014", "name": "Tas Selempang Kanvas",
      "quantity": 2, "unitPrice": 149000, "lineTotal": 298000 }
  ],
  "createdAt": "...", "updatedAt": "..."
}
```

### `GET /orders` (auth)
Query: `status`, `paymentStatus`, `search` (cocok `orderNumber`/`customerName`), `page`, `limit`. Urut `createdAt` menurun.
Item list memuat ringkasan order tanpa `items` (sertakan `itemCount`).

### `POST /orders` (auth)
Request: `{ "customerName", "customerPhone"?, "customerAddress"?, "notes"?, "items": [{ "productId", "quantity", "unitPrice"? }] }`
- `items`: 1–100 baris; `quantity` integer ≥ 1; `productId` harus produk toko (boleh nonaktif? **tidak** — harus `isActive = true`, jika tidak → `400 VALIDATION_ERROR`).
- `unitPrice` default = `products.price` saat ini; jika dikirim harus integer ≥ 0.
- `totalAmount` dihitung server = jumlah `lineTotal`.
- `orderNumber` dibuat server, format `INV-<angka>` (unik per toko). Status awal `pending`, pembayaran `unpaid`.
- Tidak mengubah stok.

`201`: `Order`. `400` · `404 NOT_FOUND` (produk tidak ada/bukan milik toko).

### `GET /orders/{id}` (auth)
`200`: `Order`. `404`.

### `PATCH /orders/{id}` (auth)
Request: subset `{ "status"?, "paymentStatus"?, "notes"? }`.
- `status` hanya transisi yang diizinkan di atas; selain itu `409 INVALID_TRANSITION`.
- `paymentStatus`: `unpaid` → `paid` (server set `paidAt = now`), `paid` → `refunded` (`paidAt` dipertahankan); selain itu `409 INVALID_TRANSITION`.
- **Efek stok**: saat transisi status ke `shipped`, server membuat `stock_movements` `reason = 'sale'`, `delta = -quantity` per item (`reference_type = 'order'`, `reference_id = order.id`, `created_by` = user). Jika stok salah satu item kurang → `409 INSUFFICIENT_STOCK` dan **seluruh perubahan dibatalkan** (transaksi DB, status tidak berubah).
- **Efek finansial (FIN-02)**: seluruh efek berada dalam transaksi yang sama dengan perubahan order (gagal salah satu → rollback total).
  - Saat transisi status menjadi `completed`, server mencatat satu `financial_transactions` `transaction_type = 'income'`, `source_type = 'order_completion'`, `order_id = order.id`, `amount = order.totalAmount` tersimpan, `status = 'posted'`, `occurred_at` = waktu transisi, memakai kategori income default aktif milik toko. Order dengan `totalAmount = 0` ditolak `409 INVALID_TRANSITION` dan seluruh PATCH rollback.
  - Cash inflow hanya untuk pembayaran aktual (`direction = 'inflow'`) pada akun default aktif milik toko, sebesar nilai pendapatan order dan `occurred_at = order.paidAt`:
    - order sudah `paid` sebelum completion atau menjadi `paid` pada PATCH completion yang sama → income transaction + cash movement dibuat bersama saat completion;
    - completion saat order masih `unpaid` → hanya income transaction;
    - order yang sudah `completed` lalu `unpaid` → `paid` → hanya cash movement (tanpa income transaction kedua).
  - Aktor pencatat harus pengguna aktif yang terdaftar di `store_members` toko tersebut; selain itu → `401 UNAUTHENTICATED` (akun nonaktif) / `403 FORBIDDEN` (bukan anggota) dan seluruh PATCH rollback. Kategori income default atau akun default yang tidak ada/tidak aktif/tidak unik → `409 CONFLICT` dan rollback. Idempotency dijaga constraint database: maksimal satu transaksi `order_completion` per order dan maksimal satu cash movement inflow per order; transisi berulang/bersamaan ditolak `409 INVALID_TRANSITION` atau `409 CONFLICT`.
  - Refund (`paid` → `refunded`) belum memiliki accounting reversal: perilaku transisi pembayaran tidak berubah dan baris finansial yang sudah tercatat tidak diubah/dihapus (keputusan refund accounting masih terbuka).
- `notes` boleh diubah kapan saja.
`200`: `Order`. `400` · `401` · `403` · `404` · `409 INVALID_TRANSITION` · `409 INSUFFICIENT_STOCK` · `409 CONFLICT`.

---

## Catatan FIN-02 — Pencatatan Pendapatan Order

Implementasi backend mengikuti aturan di atas tanpa endpoint baru. Konfigurasi default finansial per toko berasal dari migration `0009_financial_order_income_defaults.sql`: kolom `is_default` + unique partial index per toko/tipe (kategori) dan per toko (akun), backfill kategori sistem `Penjualan` (income) dan akun `Kas` (cash) untuk toko yang sudah ada, serta `financial_cash_movements.idempotency_key` unik untuk inflow order (`order:<orderId>:completion:inflow`). Toko baru wajib dibuat bersama default tersebut dalam transaksi pembuatan toko yang sama melalui `domain::finance::provision_store_defaults`; belum ada endpoint pembuatan toko pada model auth baru sehingga provisioning untuk toko baru belum terpasang di jalur HTTP.

---

## SOP QC

Objek `QcSop` (detail):
```json
{
  "id": "uuid",
  "productId": null,
  "title": "QC Tas Kanvas",
  "description": "Pemeriksaan sebelum dikirim",
  "isActive": true,
  "items": [
    { "id": "uuid", "position": 1, "instruction": "Periksa jahitan" },
    { "id": "uuid", "position": 2, "instruction": "Periksa resleting" }
  ],
  "createdAt": "...", "updatedAt": "..."
}
```

### `GET /qc-sops` (auth)
Query: `productId` (termasuk SOP umum? filter hanya jika dikirim), `isActive`, `page`, `limit`. Urut `createdAt` menurun.
`200`: list ringkasan `{ id, productId, title, description, isActive, itemCount, createdAt, updatedAt }`.

### `POST /qc-sops` (auth)
Request: `{ "title", "productId"?, "description"?, "items": [{ "instruction" }] }`
- `items` 1–50; `instruction` 1–500 karakter; `position` = urutan array mulai 1.
- `productId` opsional; jika diisi harus produk toko (`404` jika tidak).
`201`: `QcSop` detail.

### `GET /qc-sops/{id}` (auth)
`200`: `QcSop` detail. `404`.

### `PATCH /qc-sops/{id}` (auth)
Request: subset `{ "title"?, "productId"?, "description"?, "isActive"?, "items"? }`.
- Jika `items` dikirim, **mengganti seluruh** item (1–50; posisi diurutkan ulang dari 1). Item inspeksi lama tidak berubah (snapshot).
- `productId: null` membuat SOP umum.
`200`: `QcSop` detail. `400` · `404`.

---

## Inspeksi QC

Status inspeksi: `pending`, `in_progress`, `passed`, `failed`. `passed`/`failed` final.

Objek `QcInspection` (detail):
```json
{
  "id": "uuid",
  "productId": "uuid",
  "product": { "id": "uuid", "sku": "KPO-203", "name": "Kaos Polos Oversize Hitam" },
  "sopId": "uuid",
  "sop": { "id": "uuid", "title": "QC Kaos" },
  "orderId": null,
  "orderNumber": null,
  "orderItemId": null,
  "previousInspectionId": null,
  "status": "pending",
  "notes": null,
  "inspectedBy": null,
  "checks": [
    { "id": "uuid", "position": 1, "instruction": "Periksa jahitan", "passed": null, "note": null, "checkedAt": null }
  ],
  "startedAt": null,
  "completedAt": null,
  "createdAt": "...", "updatedAt": "..."
}
```

### `GET /qc-inspections` (auth)
Query: `status`, `productId`, `orderId`, `page`, `limit`. Urut `createdAt` menurun.
`200`: list ringkasan `{ id, productId, productSku, productName, sopId, sopTitle, orderId, orderNumber, previousInspectionId, status, createdAt, completedAt }`.

### `POST /qc-inspections` (auth)
Request: `{ "productId", "sopId", "orderId"?, "orderItemId"? }`
- `productId`, `sopId` harus milik toko; `sop.product_id` boleh null (umum) atau sama dengan `productId` (jika tidak cocok → `400 VALIDATION_ERROR`).
- Jika `orderId` diisi: order milik toko dan `orderItemId` (jika ada) milik order tersebut.
- Server menyalin seluruh `qc_sop_items` ke `qc_inspection_checks` (snapshot `position`, `instruction`, `sop_item_id`), `passed = null`. Status `pending`.

`201`: `QcInspection` detail. `400` · `404`.

### `GET /qc-inspections/{id}` (auth)
`200`: `QcInspection` detail. `404`.

### `PATCH /qc-inspections/{id}` (auth)
Request: `{ "checks"?: [{ "id": "check-uuid", "passed": true, "note"?: "..." }], "notes"?: "..." }`
- Hanya boleh saat status `pending` atau `in_progress`; jika sudah final → `409 INVALID_TRANSITION`.
- `checks`: setiap `id` harus milik inspeksi ini; `passed` boolean. Server mengisi `checked_at = now` saat `passed` tidak null. Semua check bersifat "full replace nilai yang dikirim" (yang tidak dikirim tidak berubah).
- Hitung status setelah update:
  - semua check `passed` tidak null dan semuanya `true` → `passed` (`completedAt = now`, `inspectedBy` = user).
  - semua check `passed` tidak null dan ada `false` → `failed` (`completedAt = now`, `inspectedBy` = user).
  - ada check terisi tapi belum semua → `in_progress` (`startedAt` = now jika masih null); `completedAt` tetap null.
  - tidak ada check terisi → `pending`.

`200`: `QcInspection` detail. `400` · `404` · `409 INVALID_TRANSITION`.

### `POST /qc-inspections/{id}/reinspect` (auth)
- Hanya untuk inspeksi berstatus `failed` dan belum memiliki inspeksi lanjutan (`previous_inspection_id = id`) → jika tidak, `409 INVALID_TRANSITION` / `409 CONFLICT`.
- Membuat inspeksi baru `pending` dengan `previous_inspection_id = id`, `productId`/`sopId`/`orderId`/`orderItemId` sama, dan salinan `checks` (posisi, instruksi, `sop_item_id`, semua `passed = null`).

`201`: `QcInspection` detail (baru).

---

## Endpoint AuthN & User Management (AXUM-06 — PostgreSQL)

Status: **aktif dan persisten di PostgreSQL**. Endpoint ini terdaftar di router Axum (`GET /health` + `/api/v1/auth/*` + `/api/v1/users/*` + `/api/v1/stores/{storeId}`) dan memakai `SqlxPool` bersama yang dibuat sekali saat startup (`AppState::from_config`) dengan `PostgresUserRepository`, `PostgresStoreMembershipRepository`, dan `PostgresStoreRepository`. Pool memakai TLS wajib `VerifyFull` (AXUM-05); kegagalan koneksi/TLS membuat startup gagal, tanpa fallback in-memory pada jalur production. Skema pengguna berasal dari `0004_users_auth_and_store_members.sql`; refresh session dari `0005_refresh_sessions.sql` (aman diterapkan pada Supabase yang sudah memiliki tabel `refresh_sessions`). Implementasi store-scoped lama (`register` dengan `storeName`/`storeCategoryCode`, token opaque + sesi DB) tetap dipertahankan di server sinkron legacy untuk test. Pada binary utama (`axum::serve`), path `/api/v1/auth/*` mengikuti kontrak bagian ini.

Pemisahan role:
- **Platform-level role** (`platformRole`): hanya `user` atau `admin`. Registrasi publik selalu `user`; client tidak dapat mengirim role lewat body.
- **Store-level role**: `owner`/`staff` adalah nilai `store_members.role` (tabel tersedia sejak AXUM-04, dipakai endpoint toko sejak AXUM-07). Nilai `owner`/`staff` **bukan** platform role dan ditolak (HTTP 400) pada endpoint Axum.
- Kolom/model legacy `users.role` dan `users.store_id` tidak dipakai sebagai sumber otorisasi platform maupun keanggotaan toko. `users.store_id` dipertahankan nullable untuk kompatibilitas legacy; otoritas keanggotaan toko hanya ada di `store_members`.

Konvensi tambahan:
- Token akses berupa **JWT HS256** (`accessToken`), dikirim `Authorization: Bearer <jwt>`. Klaim wajib untuk token Axum: `sub` (ID user), `role` (platform role `user`/`admin`), `iat`, `exp`; ditambah `iss` dan `jti`; akun tanpa toko tidak memuat `store_id`. Masa berlaku default **15 menit** (900 detik) dan dapat dikonfigurasi lewat `JWT_TTL_MINUTES` (1–1440); `expiresIn` = detik sesuai TTL. Signature dan expiration selalu divalidasi; token invalid/kedaluwarsa → `401`.
- Extractor `AuthenticatedUser` memvalidasi format Bearer, signature, expiration, klaim `role`, keberadaan user di PostgreSQL, status aktif, dan kecocokan role klaim dengan `platformRole` tersimpan. Missing/invalid/expired/legacy token tanpa `role` → `401 UNAUTHENTICATED`; role tidak mencukupi → `403 FORBIDDEN`.
- Refresh token opaque acak 32 byte (64 karakter hex) hanya dikirim lewat cookie `scm_refresh` (`HttpOnly; Path=/api/v1/auth; SameSite=Lax; Max-Age=<TTL refresh>; Secure` bila `COOKIE_SECURE=true`); database hanya menyimpan hash SHA-256-nya di `refresh_sessions.token_hash`. Refresh token tidak pernah muncul di body JSON.
- Email disimpan/dicocokkan dalam huruf kecil. Password 8–128 karakter, disimpan sebagai hash Argon2id dan tidak pernah dikembalikan.
- Rate limit per IP untuk `register`/`login`/`refresh` → `429 RATE_LIMITED` + header `Retry-After`.
- DTO memakai `deny_unknown_fields`: field asing (mis. `role`/`platformRole` saat registrasi, `passwordHash` saat PATCH) → `400 VALIDATION_ERROR`.

| Method | Path | Auth | Ringkasan |
| --- | --- | --- | --- |
| POST | `/auth/register` | – | Registrasi publik; `platformRole` selalu `user` |
| POST | `/auth/login` | – | Login email+password; menerbitkan JWT + refresh cookie |
| POST | `/auth/refresh` | cookie refresh | Rotasi refresh token; menerbitkan JWT + cookie baru |
| GET | `/auth/me` | ✔ | Profil user dari JWT dan PostgreSQL |
| POST | `/auth/logout` | ✔ | Cabut refresh session + hapus cookie `scm_refresh` (`204`) |
| POST | `/users` | admin | Buat akun (`platformRole` `user`/`admin`) |
| GET | `/users` | admin | Daftar user (`page`, `limit`, `search`) |
| GET | `/users/{id}` | admin | Detail user |
| PATCH | `/users/{id}` | admin | Ubah `fullName`/`email`/`platformRole` |
| DELETE | `/users/{id}` | admin | Nonaktifkan akun (soft delete) |

DTO `User`: `{ "id": "uuid", "fullName": "...", "email": "...", "platformRole": "user" | "admin", "isActive": true, "createdAt": "...", "updatedAt": "..." }` (tanpa password/hash). Field `createdAt`/`updatedAt` berformat RFC3339 UTC.

### `POST /auth/register` (publik)
Request: `{ "fullName", "email", "password" }` (`name` diterima sebagai alias transisi). Field privilege (`role`, `platformRole`, `isAdmin`, dll.) ditolak `400`.
`201`: `{ "message": "Registrasi berhasil.", "user": User }`. Akun aktif dengan `platformRole = "user"`.
`400` validasi · `409 CONFLICT` email sudah terdaftar · `429` rate limit.

### `POST /auth/login` (publik)
Request: `{ "email", "password" }`.
`200`: `{ "accessToken": "<jwt>", "tokenType": "Bearer", "expiresIn": 900, "user": User }` (`expiresIn` = detik sesuai TTL; default 900 = 15 menit). Header `Set-Cookie: scm_refresh=<token>; HttpOnly; Path=/api/v1/auth; SameSite=Lax; Max-Age=<TTL refresh>; Secure` (bila `COOKIE_SECURE=true`). Refresh session baru dibuat di PostgreSQL; refresh token tidak dikembalikan di JSON.
`400` validasi · `401 INVALID_CREDENTIALS` (generik untuk email tidak ada, password salah, atau akun nonaktif) · `429` rate limit.

### `POST /auth/refresh` (cookie `scm_refresh`)
Tidak memerlukan body; token dibaca dari cookie `scm_refresh`. Server melakukan hash SHA-256, mencari session aktif di PostgreSQL dalam satu transaksi, memvalidasi expiration/revocation/status akun, mencabut session lama, membuat refresh token baru (hash baru), dan menerbitkan JWT baru. Rotasi bersifat atomic; refresh token lama tidak dapat digunakan kembali.
`200`: `{ "accessToken": "<jwt baru>", "tokenType": "Bearer", "expiresIn": 900, "user": User }` + `Set-Cookie: scm_refresh=<token baru>; ...`.
`401 UNAUTHENTICATED` bila cookie tidak ada, token tidak dikenal, kedaluwarsa, sudah dicabut, atau akun nonaktif · `429` rate limit.

### `GET /auth/me` (auth)
`200`: `{ "user": User }`. Tanpa/token tidak valid/kedaluwarsa/role invalid/user nonaktif → `401 UNAUTHENTICATED`.

### `POST /auth/logout` (auth)
Memerlukan Bearer JWT valid; tanpa JWT valid → `401`. Bila cookie `scm_refresh` ada, refresh session terkait milik pengguna dicabut di PostgreSQL. `204` tanpa body + `Set-Cookie: scm_refresh=; HttpOnly; Path=/api/v1/auth; SameSite=Lax; Max-Age=0` (+ `Secure` bila dikonfigurasi). Akun dan data bisnis tidak dihapus; refresh token lama tidak dapat digunakan lagi. Access token JWT yang sudah diterbitkan tetap valid secara stateless sampai expiration (keputusan MVP; tidak ada denylist/versioning).

### `POST /users` (admin)
Request: `{ "fullName", "email", "password", "platformRole"?: "user" | "admin" }` (default `user`; alias transisi `name`/`role` diterima; `owner`/`staff` ditolak `400`).
`201`: `{ "user": User }`. `400` · `401` · `403` bukan admin · `409` email duplikat.

### `GET /users` (admin)
Query: `page` (default 1), `limit` (default 20, 1–100), `search` (nama/email, case-insensitive, maks 100 karakter).
`200`: `{ "items": [User], "page": 1, "limit": 20, "total": 0 }`. `400` · `401` · `403`.

### `GET /users/{id}` (admin)
`200`: `{ "user": User }`. `400` UUID tidak valid · `401` · `403` · `404`.

### `PATCH /users/{id}` (admin)
Request: kombinasi `fullName`, `email`, `platformRole` (alias `name`/`role`); minimal satu field. Password/hash dan nilai `owner`/`staff` tidak diterima (`400`).
`200`: `{ "user": User }`. `400` · `401` · `403` · `404` · `409` email duplikat.

### `DELETE /users/{id}` (admin)
Menonaktifkan akun (`isActive = false`), data tidak dihapus. `204`. `400` · `401` · `403` · `404`. Akun nonaktif tidak dapat login dan tokennya ditolak.

### Known issues (AXUM-06/07)
- Belum ada provisioning admin awal untuk produksi; admin di-seed lewat SQL/repository test/lokal.
- Endpoint legacy `/auth/register` dan `/auth/login` (store-scoped) tetap memakai kontrak lama di server sinkron.
- Logout tidak mencabut access token JWT yang masih berlaku sampai expiration (stateless MVP); refresh session dicabut dan cookie dihapus.
- Frontend masih mock/read-only dan belum memanggil API ini; penghapusan access token di sisi frontend saat logout menjadi tanggung jawab pemilik frontend.
- Belum ada endpoint registrasi toko, undangan staf, atau manajemen anggota toko (di luar scope AXUM-07); keanggotaan saat ini diisi lewat SQL/repository/admin terpisah.
- Access token JWT tidak memuat role toko; role toko selalu dibaca ulang dari `store_members` pada setiap request (perubahan/penghapusan membership langsung berlaku).

---

## Otorisasi Tingkat Toko (AXUM-07 — PostgreSQL)

Fondasi otorisasi toko membaca keanggotaan dari tabel `store_members` (SQLx, query parameterized) berdasarkan `(user_id, store_id)` dan role toko (`owner`/`staff`). Pemeriksaan dilakukan di backend pada setiap request: `AuthenticatedUser` memvalidasi JWT dan akun platform terlebih dahulu, lalu authorization layer memeriksa keanggotaan/role toko. Tidak ada pembacaan `users.role`/`users.store_id` legacy untuk keputusan ini. `platformRole = "admin"` **tidak** otomatis menjadi `owner`/`staff` toko mana pun; admin tetap harus punya baris `store_members` yang sah.

Aturan role toko per operasi (AXUM-09):
- `owner`: membaca detail toko dan mengubah data toko (`PATCH`).
- `staff`: hanya membaca detail toko.
- Membaca pesanan toko (`ViewOrder`, fondasi repository AXUM-09; belum ada endpoint HTTP order): `owner` dan `staff` diizinkan sebagai asumsi operasional paling sempit; tidak ada operasi mutasi pesanan yang ditambahkan pada tiket ini.
- Bukan anggota `store_members` untuk toko tersebut → `404 NOT_FOUND` (baik toko ada maupun tidak; mencegah enumerasi toko). Anggota yang role-nya tidak memiliki permission operasi (mis. `staff` pada `PATCH`) → `403 FORBIDDEN`.
- `storeId` hanya diambil dari path URL. Body request memakai `deny_unknown_fields` sehingga field seperti `storeId`/`role` ditolak `400 VALIDATION_ERROR`; query string seperti `?storeId=...` tidak dipakai untuk identitas/otorisasi.

| Method | Path | Auth | Ringkasan |
| --- | --- | --- | --- |
| GET | `/stores/{storeId}` | JWT + anggota toko (`owner`/`staff`) | Detail toko + role keanggotaan pemanggil |
| PATCH | `/stores/{storeId}` | JWT + `owner` toko | Ubah nama toko |

### `GET /stores/{storeId}` (anggota toko)
`200`: `{ "store": { "id": "uuid", "name": "...", "categoryId": 1, "createdAt": "...", "updatedAt": "..." }, "membership": { "role": "owner" | "staff" } }`.
`400 VALIDATION_ERROR` `storeId` bukan UUID · `401 UNAUTHENTICATED` tanpa/token invalid/akun nonaktif · `404 NOT_FOUND` bukan anggota toko atau toko tidak ada.

### `PATCH /stores/{storeId}` (owner toko)
Request: `{ "name": "..." }` (trim, 1–120 karakter). Field asing (`storeId`, `role`, dll.) ditolak `400 VALIDATION_ERROR`.
`200`: `{ "store": Store }`. `400` validasi · `401` · `403` role `staff` (anggota tanpa permission manage) · `404` bukan anggota toko atau toko tidak ada.

### Catatan verifikasi keamanan (AXUM-07)
- AuthN (JWT HS256, signature, expiration, klaim `role` vs `platform_role`, akun nonaktif), Platform AuthZ (`/users` hanya admin), rate limiter (`register`/`login`/`refresh` → `429` + `Retry-After` tanpa efek samping DB), dan CORS dev/production diaudit tanpa bug; cakupan test ditambah di `backend/tests/axum_store_security.rs` (PostgreSQL nyata, TLS).
- Perubahan membership/role di `store_members` langsung memengaruhi request berikutnya tanpa perlu token baru; token JWT tetap stateless dan hanya membawa identitas + platform role.

### Hardening authorization atomik (AXUM-08)
- **Audit:** satu-satunya permukaan store-scoped di router Axum adalah `GET/PATCH /api/v1/stores/{storeId}`. Sebelum AXUM-08, `authorize_store_member` membaca `store_members` lalu query `stores` dijalankan terpisah (dan `PATCH` melakukan `UPDATE` terpisah), sehingga membership yang dicabut/diturunkan di antara cek dan operasi masih dapat disusupi mutasi (TOCTOU). Pengecekan `is_active` hanya ada di extractor `AuthenticatedUser`. Endpoint bisnis legacy di server sinkron memakai token sesi opaque yang terikat `store_id` dan belum memakai `store_members`; tidak diubah dan berada di luar scope AXUM-08.
- **Implementasi:** `StoreAccessRepository` (PostgreSQL + in-memory parity) menjadi jalur tunggal otorisasi toko.
  - `GET`: satu query `users LEFT JOIN store_members LEFT JOIN stores` sehingga status akun, keanggotaan/role, dan data toko dibaca dari snapshot yang sama. Akun nonaktif → `401`, bukan anggota → `404` (AXUM-09), data toko hilang → `404`.
  - `PATCH`: transaksi PostgreSQL dengan urutan lock tetap `users` (`SELECT is_active ... FOR SHARE`) → `store_members` (`SELECT ... FOR UPDATE`) → `stores` (`UPDATE ... RETURNING`). Role diperiksa terhadap matriks izin (`owner` untuk manage; `owner`/`staff` untuk view) di dalam transaksi; transaksi hanya commit setelah `UPDATE` sukses. Penolakan otorisasi mengembalikan `401`/`403`/`404` tanpa mutasi database.
- **Semantik konkurensi:** revocation/role change yang commit sebelum mutasi memperoleh lock akan membuat mutasi ditolak (`404` bila membership sudah dicabut, `403` bila role diturunkan); jika mutasi memperoleh lock lebih dulu, mutasi selesai dan commit sebelum revocation/role change berlaku. Deaktivasi akun yang commit lebih dulu membuat mutasi ditolak `401` meskipun extractor sempat membaca user aktif. Kontrak request/response tidak berubah selain semantik non-member menjadi `404` (AXUM-09).
- **Test:** `backend/tests/axum_store_security.rs` mencakup skenario konkuren dengan transaksi/koneksi PostgreSQL terpisah: pencabutan membership vs `PATCH`, demosi/promosi role vs `PATCH`, dan deaktivasi akun vs `PATCH`; unauthorized tidak mengubah nama maupun `updated_at` toko.

### Fondasi otorisasi multi-tenant (AXUM-09)
- `StoreContext { user_id, store_id, role }` dibangun hanya setelah `AuthenticatedUser` (JWT) dan keanggotaan `store_members` diverifikasi database; JWT tetap tidak memuat `store_id`/role toko.
- `StoreAuthorizationService` independen dari Axum menerima identitas user, `store_id`, dan operasi (`ViewStore`/`ManageStore`/`ViewOrder`), lalu memeriksa pasangan `user_id`/`store_id` melalui repository pada setiap panggilan tanpa cache membership/role.
- Extractor `VerifiedStore` mengambil `storeId` dari nested route `/stores/{storeId}/...` dan memverifikasi ke database sebelum handler menerima `StoreContext`; body/query tidak dapat mengganti `storeId` atau role.
- Repository order minimum (`get_order_for_member`) memfilter `orders.id` bersama `orders.store_id` dan keanggotaan dalam query yang sama; pesanan toko lain, tidak ada, atau pemanggil non-member menghasilkan `404` (service `get_order`; belum ada endpoint HTTP order pada tiket ini). `orderId`/`storeId` bukan UUID → `400 VALIDATION_ERROR`.
- Mutasi sensitif (`PATCH`) tetap menjalankan validasi membership/role + `UPDATE` dalam transaksi yang sama dengan lock order `users` → `store_members` → `stores`; `StoreContext` dari extractor tidak pernah dipercaya sebagai bukti otorisasi akhir.

---

## Di luar cakupan v1
- `/asisten-ai` (masih placeholder "SEGERA HADIR" di frontend).
- Reset/lupa password (halaman placeholder), verifikasi email, manajemen staf/undangan user, upload file, dan notifikasi.
- Endpoint di luar daftar ini harus disepakati dan ditambahkan ke dokumen ini terlebih dahulu.
