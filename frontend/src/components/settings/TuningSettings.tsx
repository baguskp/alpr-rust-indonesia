import { useEffect, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Loader2, Save, SlidersHorizontal, AlertTriangle } from 'lucide-react';

import { Card, CardContent, CardHeader, CardTitle, CardDescription } from '@/components/ui/card';
import { Label } from '@/components/ui/label';
import { Slider } from '@/components/ui/slider';
import { AXIOS_INSTANCE } from '@/lib/rust_api/custom-axios';

type Tuning = {
  SNAPSHOT_CROP_PADDING: number;
  PLATE_DETECTOR_CONF: number;
  PLATE_MIN_VOTES: number;
  PLATE_VOTE_WINDOW_SECS: number;
  PLATE_DEBOUNCE_SECS: number;
  PLATE_PASS_WINDOW_SECS: number;
  PLATE_MIN_LEN: number;
  PLATE_MIN_WIDTH_PX: number;
  PLATE_UNCERTAIN_CHAR_SCORE: number;
  UNCONFIRMED_MIN_CONFIDENCE: number;
  STORE_UNCONFIRMED: boolean;
  PLATE_REQUIRE_DIGITS: boolean;
  SECOND_OPINION_ENABLED: boolean;
  PLATE_DETECTOR_INPUT: number;
  PLATE_NMS_IOU: number;
  PLATE_TILE_GRID: number;
  PLATE_TILE_OVERLAP: number;
  PLATE_CHAR_MIN_VOTES: number;
  PLATE_MAX_LEN: number;
  PLATE_PREFIX_MAX: number;
  PLATE_DIGITS_MAX: number;
  PLATE_SUFFIX_MAX: number;
  PLATE_CROP_PADDING: number;
  PLATE_CROP_UPSCALE: number;
  SNAPSHOT_CROP_UPSCALE: number;
  SNAPSHOT_CROP_QUALITY: number;
  SNAPSHOT_QUALITY: number;
  UNCONFIRMED_COOLDOWN_SECS: number;
  RECTIFY_TIMEOUT_SECS: number;
  UPSCALE_TIMEOUT_SECS: number;
  UPSCALE_MIN_CONFIDENCE: number;
  ENRICHMENT_CONCURRENCY: number;
  SECOND_OPINION_CONCURRENCY: number;
  HISTORY_REFERENCE_WINDOW_MINUTES: number;
  HISTORY_REFERENCE_MAX_CANDIDATES: number;
  HISTORY_REFERENCE_MIN_CONFIDENCE: number;
  WEBHOOK_TIMEOUT_SECS: number;
  WEBHOOK_RETRY_MAX: number;
  GATE_TIMEOUT_SECS: number;
  NOTIFY_TZ_OFFSET_HOURS: number;
  RECTIFY_ENABLED: boolean;
  WEBHOOK_ALLOW_PRIVATE: boolean;
  defaults: Record<string, number | boolean>;
};

const QUERY_KEY = ['tuning'];

const toNum = (v: number | readonly number[]) => (typeof v === 'number' ? v : v[0]);

function Row({
  label,
  hint,
  value,
  display,
  defaultValue,
  min,
  max,
  step,
  onCommit,
}: {
  label: string;
  hint: string;
  value: number;
  display: string;
  defaultValue?: number | boolean;
  min: number;
  max: number;
  step: number;
  onCommit: (value: number) => void;
}) {
  const [local, setLocal] = useState(value);

  useEffect(() => setLocal(value), [value]);

  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between gap-2">
        <Label>{label}</Label>
        <div className="flex items-center gap-2">
          {defaultValue !== undefined && (
            <span
              className="text-[11px] text-muted-foreground"
              title="Nilai default pabrik"
            >
              default {String(defaultValue)}
            </span>
          )}
          <span className="font-mono rounded bg-muted px-2 py-0.5 text-sm">{display}</span>
        </div>
      </div>
      <Slider
        value={[local]}
        onValueChange={(v) => setLocal(toNum(v))}
        onValueCommitted={(v) => onCommit(toNum(v))}
        min={min}
        max={max}
        step={step}
        className="w-full"
      />
      <p className="text-xs text-muted-foreground">{hint}</p>
    </div>
  );
}

/** Pengaturan perilaku deteksi dalam bahasa awam (tanpa istilah teknis). */
export default function TuningSettings() {
  const queryClient = useQueryClient();

  const { data, isLoading } = useQuery({
    queryKey: QUERY_KEY,
    queryFn: () => AXIOS_INSTANCE.get<Tuning>('/api/settings/tuning').then((r) => r.data),
  });

  const save = useMutation({
    mutationFn: (patch: Partial<Tuning>) =>
      AXIOS_INSTANCE.put<Tuning>('/api/settings/tuning', patch).then((r) => r.data),
    onSuccess: (updated) => queryClient.setQueryData(QUERY_KEY, updated),
  });

  const set = (patch: Partial<Tuning>) => save.mutate(patch);

  // Setelan global mesin LPR (bisa ditimpa per kamera di Settings > Kamera)
  const { data: engineData } = useQuery({
    queryKey: ['lpr-engine'],
    queryFn: () =>
      AXIOS_INSTANCE.get<{ engine: string }>('/api/settings/lpr-engine').then((r) => r.data),
  });
  const saveEngine = useMutation({
    mutationFn: (engine: string) =>
      AXIOS_INSTANCE.put<{ engine: string }>('/api/settings/lpr-engine', { engine }).then(
        (r) => r.data,
      ),
    onSuccess: (res) => queryClient.setQueryData(['lpr-engine'], res),
  });

  if (isLoading || !data) {
    return (
      <Card className="w-full min-w-full h-fit">
        <CardContent className="flex items-center gap-2 py-8 text-sm text-muted-foreground">
          <Loader2 className="h-4 w-4 animate-spin" /> Memuat pengaturan deteksi…
        </CardContent>
      </Card>
    );
  }

  return (
    <Card className="w-full min-w-full h-fit">
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <SlidersHorizontal size={18} />
          Pengaturan Deteksi
          {save.isPending && <Loader2 className="h-4 w-4 animate-spin text-muted-foreground" />}
          {save.isSuccess && !save.isPending && <Save size={14} className="text-emerald-500" />}
        </CardTitle>
        <CardDescription>
          Perubahan langsung berlaku, tanpa restart. Nilai awal sudah disetel untuk kondisi normal.
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-7">
        <div className="space-y-4 rounded-md border border-cyan-500/30 bg-cyan-500/5 p-3">
          <div>
            <p className="text-sm font-semibold">Pembanding History</p>
            <p className="text-xs text-muted-foreground">
              Saat memeriksa plat, tampilkan tangkapan sebelumnya dari semua kamera sebagai pembanding.
            </p>
          </div>
          <Row
            label="Rentang pencarian ke belakang"
            display={`${data.HISTORY_REFERENCE_WINDOW_MINUTES} menit`}
            value={data.HISTORY_REFERENCE_WINDOW_MINUTES}
            defaultValue={data.defaults?.HISTORY_REFERENCE_WINDOW_MINUTES}
            min={1}
            max={120}
            step={1}
            hint="Hanya history sebelum waktu tangkapan yang sedang diperiksa."
            onCommit={(v) => set({ HISTORY_REFERENCE_WINDOW_MINUTES: v })}
          />
          <Row
            label="Jumlah kandidat maksimum"
            display={`${data.HISTORY_REFERENCE_MAX_CANDIDATES} kandidat`}
            value={data.HISTORY_REFERENCE_MAX_CANDIDATES}
            defaultValue={data.defaults?.HISTORY_REFERENCE_MAX_CANDIDATES}
            min={1}
            max={10}
            step={1}
            hint="Kandidat terbaik ditampilkan agar nyaman dibaca, terutama di ponsel."
            onCommit={(v) => set({ HISTORY_REFERENCE_MAX_CANDIDATES: v })}
          />
          <Row
            label="Batas confidence dianggap ragu"
            display={`${Math.round(data.HISTORY_REFERENCE_MIN_CONFIDENCE * 100)}%`}
            value={data.HISTORY_REFERENCE_MIN_CONFIDENCE}
            defaultValue={data.defaults?.HISTORY_REFERENCE_MIN_CONFIDENCE}
            min={0.5}
            max={1}
            step={0.01}
            hint="Bila confidence di bawah nilai ini (atau plat mengandung '?'), kandidat terkuat dari seluruh history diisikan ke kolom koreksi. Tetap harus diperiksa dan disimpan manual."
            onCommit={(v) => set({ HISTORY_REFERENCE_MIN_CONFIDENCE: v })}
          />
        </div>

        <div className="space-y-2 rounded-md border p-3">
          <Label htmlFor="lprEngineGlobal">Mesin pembaca plat (LPR) — default semua kamera</Label>
          <select
            id="lprEngineGlobal"
            value={engineData?.engine ?? 'rust'}
            disabled={!engineData || saveEngine.isPending}
            onChange={(e) => saveEngine.mutate(e.target.value)}
            className="flex h-10 w-full items-center rounded-md border border-input bg-background px-3 py-2 text-sm"
          >
            <option value="rust">Rust lokal (YOLO + PaddleOCR)</option>
            <option value="fastalpr">FastALPR penuh (deteksi + OCR)</option>
            <option value="fastalpr-ocr">FastALPR OCR (deteksi Rust)</option>
          </select>
          <p className="text-xs text-muted-foreground">
            Berlaku langsung (tanpa restart) untuk kamera yang tidak punya pilihan mesin sendiri
            (Settings → Kamera → Edit → “Mesin LPR kamera ini”). Uji A/B: FastALPR terbaca lebih
            baik pada beberapa crop nyata (mis. angka 4), tetapi belum diuji untuk semua kamera.
          </p>
        </div>

        <Row
          label="Ruang tambahan crop bukti (piksel)"
          display={`${data.SNAPSHOT_CROP_PADDING} px`}
          value={data.SNAPSHOT_CROP_PADDING}
          defaultValue={data.defaults?.SNAPSHOT_CROP_PADDING}
          min={0}
          max={40}
          step={1}
          hint="Menambah area di sekitar kotak plat pada crop bukti/History, supaya huruf yang sedikit di luar kotak tidak terpotong. Tidak mengubah input OCR maupun hasil baca. 12–16 px cocok untuk 1080p."
          onCommit={(v) => set({ SNAPSHOT_CROP_PADDING: v })}
        />

        <Row
          label="Panjang minimal plat"
          display={`${data.PLATE_MIN_LEN} karakter`}
          value={data.PLATE_MIN_LEN}
          defaultValue={data.defaults?.PLATE_MIN_LEN}
          min={3}
          max={8}
          step={1}
          hint="Bacaan yang lebih pendek dari ini ditolak (mengurangi bacaan terpotong seperti 'K1L' atau 'W5T'). Plat RI normalnya 5–8 karakter; 3 = izinkan plat pendek yang sah (mis. D 1 A)."
          onCommit={(v) => set({ PLATE_MIN_LEN: v })}
        />

        <Row
          label="Lebar minimal plat di frame (piksel)"
          display={`${data.PLATE_MIN_WIDTH_PX} px`}
          value={data.PLATE_MIN_WIDTH_PX}
          defaultValue={data.defaults?.PLATE_MIN_WIDTH_PX}
          min={0}
          max={200}
          step={5}
          hint="Deteksi plat yang lebih sempit dari ini ditolak sebelum OCR (mengurangi bacaan ngawur dari plat kecil/blur). 0 = tanpa batas. Untuk 1080p disarankan 60–80 px; plat nyaman dibaca ±100–120 px."
          onCommit={(v) => set({ PLATE_MIN_WIDTH_PX: v })}
        />

        <Row
          label="Tandai '?' bila karakter kurang yakin"
          display={
            data.PLATE_UNCERTAIN_CHAR_SCORE > 0
              ? `di bawah ${Math.round(data.PLATE_UNCERTAIN_CHAR_SCORE * 100)}%`
              : 'nonaktif'
          }
          value={data.PLATE_UNCERTAIN_CHAR_SCORE}
          defaultValue={data.defaults?.PLATE_UNCERTAIN_CHAR_SCORE}
          min={0}
          max={0.95}
          step={0.05}
          hint="Huruf/angka dengan keyakinan OCR di bawah ini diganti '?' (jumlah & posisi karakter tetap) dan masuk kategori 'Masih ragu (?)' di History untuk dikoreksi. 0 = nonaktif. Hanya berlaku untuk engine Rust (FastALPR tidak memberi skor per karakter)."
          onCommit={(v) => set({ PLATE_UNCERTAIN_CHAR_SCORE: v })}
        />

        <Row
          label="Kepekaan mendeteksi plat"
          display={`${Math.round(data.PLATE_DETECTOR_CONF * 100)}%`}
          value={data.PLATE_DETECTOR_CONF}
          defaultValue={data.defaults?.PLATE_DETECTOR_CONF}
          min={0.05}
          max={0.95}
          step={0.05}
          hint="Turunkan bila plat truk sering tidak tertangkap. Naikkan bila banyak kotak yang sebenarnya bukan plat (mis. kerucut, tulisan papan)."
          onCommit={(v) => set({ PLATE_DETECTOR_CONF: v })}
        />

        <Row
          label="Plat harus terbaca sama minimal"
          display={`${data.PLATE_MIN_VOTES} kali`}
          value={data.PLATE_MIN_VOTES}
          defaultValue={data.defaults?.PLATE_MIN_VOTES}
          min={1}
          max={5}
          step={1}
          hint="Makin banyak, makin yakin platnya benar — tapi kendaraan yang lewat terlalu cepat bisa tidak tercatat."
          onCommit={(v) => set({ PLATE_MIN_VOTES: v })}
        />

        <Row
          label="Batas waktu mengumpulkan bacaan"
          display={`${data.PLATE_VOTE_WINDOW_SECS} detik`}
          value={data.PLATE_VOTE_WINDOW_SECS}
          defaultValue={data.defaults?.PLATE_VOTE_WINDOW_SECS}
          min={2}
          max={30}
          step={1}
          hint="Berapa lama sistem menunggu bacaan ulang yang sama sebelum menyerah. Perpanjang bila kendaraan berhenti sebentar."
          onCommit={(v) => set({ PLATE_VOTE_WINDOW_SECS: v })}
        />

        <Row
          label="Jeda sebelum plat yang sama dicatat lagi"
          display={`${data.PLATE_DEBOUNCE_SECS} detik`}
          value={data.PLATE_DEBOUNCE_SECS}
          defaultValue={data.defaults?.PLATE_DEBOUNCE_SECS}
          min={5}
          max={300}
          step={5}
          hint="Mencegah satu kendaraan tercatat berkali-kali. Perpanjang bila kendaraan antre lama di depan kamera."
          onCommit={(v) => set({ PLATE_DEBOUNCE_SECS: v })}
        />

        <Row
          label="Satu kendaraan = satu catatan (gabung bacaan mirip)"
          display={`${data.PLATE_PASS_WINDOW_SECS} detik`}
          value={data.PLATE_PASS_WINDOW_SECS}
          defaultValue={data.defaults?.PLATE_PASS_WINDOW_SECS}
          min={3}
          max={60}
          step={1}
          hint="Dalam rentang ini, bacaan plat yang mirip (beda 1–2 huruf, mis. B7673TDA vs G7673TDA) dianggap kendaraan yang sama sehingga tidak tercatat berulang. Perpanjang bila satu truk masih tercatat 2–3 kali."
          onCommit={(v) => set({ PLATE_PASS_WINDOW_SECS: v })}
        />

        <div className="space-y-3 rounded-md border p-3">
          <label className="flex items-start gap-2 text-sm">
            <input
              type="checkbox"
              className="mt-0.5 h-4 w-4"
              checked={data.STORE_UNCONFIRMED}
              onChange={(e) => set({ STORE_UNCONFIRMED: e.target.checked })}
            />
            <span>
              <span className="font-medium">Simpan bacaan yang belum yakin <span className="text-xs font-normal text-muted-foreground">(default: nonaktif)</span></span>
              <span className="block text-xs text-muted-foreground">
                Untuk pemantauan: bacaan satu kali tetap disimpan sebagai “belum terverifikasi”.
                Bacaan ini <b>tidak</b> akan membuka gerbang.
              </span>
            </span>
          </label>

          {data.STORE_UNCONFIRMED && (
            <Row
              label="Keyakinan minimal untuk bacaan ragu"
              display={`${Math.round(data.UNCONFIRMED_MIN_CONFIDENCE * 100)}%`}
              value={data.UNCONFIRMED_MIN_CONFIDENCE}
          defaultValue={data.defaults?.UNCONFIRMED_MIN_CONFIDENCE}
              min={0.5}
              max={0.99}
              step={0.01}
              hint="Hanya bacaan dengan keyakinan di atas angka ini yang disimpan."
              onCommit={(v) => set({ UNCONFIRMED_MIN_CONFIDENCE: v })}
            />
          )}
        </div>

        <label className="flex items-start gap-2 rounded-md border border-cyan-500/30 bg-cyan-500/5 p-3 text-sm">
          <input
            type="checkbox"
            className="mt-0.5 h-4 w-4"
            checked={data.SECOND_OPINION_ENABLED}
            onChange={(e) => set({ SECOND_OPINION_ENABLED: e.target.checked })}
          />
          <span>
            <span className="font-medium">Second opinion FastALPR setelah crop stabil <span className="text-xs font-normal text-muted-foreground">(default: aktif)</span></span>
            <span className="block text-xs text-muted-foreground">
              Rust tetap membaca setiap frame. FastALPR hanya dipanggil setelah event plat stabil,
              secara async dan maksimal 2 proses bersamaan. Hasilnya disimpan sebagai pembanding,
              tanpa memengaruhi gerbang atau webhook.
            </span>
          </span>
        </label>

        <label className="flex items-start gap-2 text-sm">
          <input
            type="checkbox"
            className="mt-0.5 h-4 w-4"
            checked={data.PLATE_REQUIRE_DIGITS}
            onChange={(e) => set({ PLATE_REQUIRE_DIGITS: e.target.checked })}
          />
          <span>
            <span className="font-medium">Wajib berbentuk plat Indonesia <span className="text-xs font-normal text-muted-foreground">(default: aktif)</span></span>
            <span className="block text-xs text-muted-foreground">
              Menolak hasil yang bukan pola plat (huruf–angka–huruf). Biarkan aktif; mematikan ini
              membuat tulisan papan/spanduk bisa tercatat sebagai plat.
            </span>
          </span>
        </label>

        <div className="border-t pt-4">
          <p className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Deteksi & format (lanjutan)</p>
        </div>
        <Row
          label="Ukuran input detektor (piksel)"
          display={`${data.PLATE_DETECTOR_INPUT}`}
          value={data.PLATE_DETECTOR_INPUT}
          defaultValue={data.defaults?.PLATE_DETECTOR_INPUT}
          min={320}
          max={1280}
          step={64}
          hint="Resolusi input YOLO. Lebih besar membantu plat kecil tapi lebih lambat; 640 default. Perubahan berlaku untuk pipeline baru (restart backend)."
          onCommit={(v) => set({ PLATE_DETECTOR_INPUT: v })}
        />
        <Row
          label="Ambang NMS kotak plat"
          display={`${data.PLATE_NMS_IOU}`}
          value={data.PLATE_NMS_IOU}
          defaultValue={data.defaults?.PLATE_NMS_IOU}
          min={0.1}
          max={0.9}
          step={0.05}
          hint="Kotak yang tumpang tindih di atas nilai ini digabung. Naikkan bila satu plat terdeteksi ganda."
          onCommit={(v) => set({ PLATE_NMS_IOU: v })}
        />
        <Row
          label="ROI tiling (NxN)"
          display={`${data.PLATE_TILE_GRID}`}
          value={data.PLATE_TILE_GRID}
          defaultValue={data.defaults?.PLATE_TILE_GRID}
          min={1}
          max={4}
          step={1}
          hint="1 = nonaktif. 2 = deteksi dibagi 4 tile agar plat lebih besar di input detektor. Benchmark 665 sampel: exact turun (15.8% → 12.5%), jadi biarkan 1."
          onCommit={(v) => set({ PLATE_TILE_GRID: v })}
        />
        <Row
          label="Overlap tile"
          display={`${data.PLATE_TILE_OVERLAP}`}
          value={data.PLATE_TILE_OVERLAP}
          defaultValue={data.defaults?.PLATE_TILE_OVERLAP}
          min={0}
          max={0.4}
          step={0.05}
          hint="Fraksi tumpang tindih antar tile saat tiling aktif."
          onCommit={(v) => set({ PLATE_TILE_OVERLAP: v })}
        />
        <Row
          label="Minimal suara karakter konsisten"
          display={`${data.PLATE_CHAR_MIN_VOTES}`}
          value={data.PLATE_CHAR_MIN_VOTES}
          defaultValue={data.defaults?.PLATE_CHAR_MIN_VOTES}
          min={2}
          max={5}
          step={1}
          hint="Berapa kali karakter yang sama harus muncul sebelum '?' dipulihkan oleh voting karakter."
          onCommit={(v) => set({ PLATE_CHAR_MIN_VOTES: v })}
        />
        <Row
          label="Panjang maksimal plat"
          display={`${data.PLATE_MAX_LEN}`}
          value={data.PLATE_MAX_LEN}
          defaultValue={data.defaults?.PLATE_MAX_LEN}
          min={3}
          max={12}
          step={1}
          hint="Bacaan lebih panjang dari ini ditolak."
          onCommit={(v) => set({ PLATE_MAX_LEN: v })}
        />
        <Row
          label="Maksimal huruf depan"
          display={`${data.PLATE_PREFIX_MAX}`}
          value={data.PLATE_PREFIX_MAX}
          defaultValue={data.defaults?.PLATE_PREFIX_MAX}
          min={1}
          max={4}
          step={1}
          hint="Jumlah maksimal huruf kode wilayah di pola plat RI."
          onCommit={(v) => set({ PLATE_PREFIX_MAX: v })}
        />
        <Row
          label="Maksimal angka"
          display={`${data.PLATE_DIGITS_MAX}`}
          value={data.PLATE_DIGITS_MAX}
          defaultValue={data.defaults?.PLATE_DIGITS_MAX}
          min={1}
          max={6}
          step={1}
          hint="Jumlah maksimal angka nomor plat."
          onCommit={(v) => set({ PLATE_DIGITS_MAX: v })}
        />
        <Row
          label="Maksimal huruf belakang"
          display={`${data.PLATE_SUFFIX_MAX}`}
          value={data.PLATE_SUFFIX_MAX}
          defaultValue={data.defaults?.PLATE_SUFFIX_MAX}
          min={1}
          max={4}
          step={1}
          hint="Jumlah maksimal huruf akhir plat."
          onCommit={(v) => set({ PLATE_SUFFIX_MAX: v })}
        />
        <div className="border-t pt-4">
          <p className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Crop OCR (lanjutan)</p>
        </div>
        <Row
          label="Padding crop input OCR (piksel)"
          display={`${data.PLATE_CROP_PADDING}`}
          value={data.PLATE_CROP_PADDING}
          defaultValue={data.defaults?.PLATE_CROP_PADDING}
          min={0}
          max={20}
          step={1}
          hint="Area tambahan di sekitar kotak plat yang dibaca OCR. Menaikkan bisa menyelamatkan huruf terpotong tapi mengubah input OCR — uji benchmark dulu."
          onCommit={(v) => set({ PLATE_CROP_PADDING: v })}
        />
        <Row
          label="Upscale crop input OCR (kali)"
          display={`${data.PLATE_CROP_UPSCALE}`}
          value={data.PLATE_CROP_UPSCALE}
          defaultValue={data.defaults?.PLATE_CROP_UPSCALE}
          min={1}
          max={8}
          step={1}
          hint="Perbesaran crop sebelum OCR. Default 3×."
          onCommit={(v) => set({ PLATE_CROP_UPSCALE: v })}
        />
        <div className="border-t pt-4">
          <p className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Bukti & penyimpanan (lanjutan)</p>
        </div>
        <Row
          label="Upscale crop bukti (kali)"
          display={`${data.SNAPSHOT_CROP_UPSCALE}`}
          value={data.SNAPSHOT_CROP_UPSCALE}
          defaultValue={data.defaults?.SNAPSHOT_CROP_UPSCALE}
          min={1}
          max={8}
          step={1}
          hint="Perbesaran crop yang disimpan untuk History."
          onCommit={(v) => set({ SNAPSHOT_CROP_UPSCALE: v })}
        />
        <Row
          label="Kualitas WebP crop bukti"
          display={`${data.SNAPSHOT_CROP_QUALITY}`}
          value={data.SNAPSHOT_CROP_QUALITY}
          defaultValue={data.defaults?.SNAPSHOT_CROP_QUALITY}
          min={20}
          max={95}
          step={5}
          hint="Kualitas kompresi crop bukti (20–95)."
          onCommit={(v) => set({ SNAPSHOT_CROP_QUALITY: v })}
        />
        <Row
          label="Kualitas WebP full frame"
          display={`${data.SNAPSHOT_QUALITY}`}
          value={data.SNAPSHOT_QUALITY}
          defaultValue={data.defaults?.SNAPSHOT_QUALITY}
          min={20}
          max={95}
          step={5}
          hint="Kualitas kompresi snapshot full frame (20–95)."
          onCommit={(v) => set({ SNAPSHOT_QUALITY: v })}
        />
        <div className="border-t pt-4">
          <p className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Rectification & pasca-proses</p>
        </div>
        <Row
          label="Timeout rectification (detik)"
          display={`${data.RECTIFY_TIMEOUT_SECS}`}
          value={data.RECTIFY_TIMEOUT_SECS}
          defaultValue={data.defaults?.RECTIFY_TIMEOUT_SECS}
          min={1}
          max={15}
          step={1}
          hint="Batas waktu sidecar rectify; lewat dari ini record memakai crop asli."
          onCommit={(v) => set({ RECTIFY_TIMEOUT_SECS: v })}
        />
        <Row
          label="Timeout ESRGAN (detik)"
          display={`${data.UPSCALE_TIMEOUT_SECS}`}
          value={data.UPSCALE_TIMEOUT_SECS}
          defaultValue={data.defaults?.UPSCALE_TIMEOUT_SECS}
          min={1}
          max={120}
          step={5}
          hint="Batas waktu sidecar upscale."
          onCommit={(v) => set({ UPSCALE_TIMEOUT_SECS: v })}
        />
        <Row
          label="Keyakinan minimal untuk ESRGAN otomatis"
          display={`${Math.round(data.UPSCALE_MIN_CONFIDENCE * 100)}%`}
          value={data.UPSCALE_MIN_CONFIDENCE}
          defaultValue={data.defaults?.UPSCALE_MIN_CONFIDENCE}
          min={0}
          max={1}
          step={0.05}
          hint="Hanya record dengan confidence di atas ini yang di-upscale otomatis (jika UPSCALE diaktifkan)."
          onCommit={(v) => set({ UPSCALE_MIN_CONFIDENCE: v })}
        />
        <Row
          label="Enrichment paralel"
          display={`${data.ENRICHMENT_CONCURRENCY}`}
          value={data.ENRICHMENT_CONCURRENCY}
          defaultValue={data.defaults?.ENRICHMENT_CONCURRENCY}
          min={1}
          max={4}
          step={1}
          hint="Jumlah rectification/upscale yang jalan bersamaan. Sisanya memakai crop asli."
          onCommit={(v) => set({ ENRICHMENT_CONCURRENCY: v })}
        />
        <Row
          label="Second opinion paralel"
          display={`${data.SECOND_OPINION_CONCURRENCY}`}
          value={data.SECOND_OPINION_CONCURRENCY}
          defaultValue={data.defaults?.SECOND_OPINION_CONCURRENCY}
          min={1}
          max={4}
          step={1}
          hint="Jumlah panggilan FastALPR pembanding yang jalan bersamaan."
          onCommit={(v) => set({ SECOND_OPINION_CONCURRENCY: v })}
        />
        <Row
          label="Jeda simpan bacaan ragu berikutnya (detik)"
          display={`${data.UNCONFIRMED_COOLDOWN_SECS}`}
          value={data.UNCONFIRMED_COOLDOWN_SECS}
          defaultValue={data.defaults?.UNCONFIRMED_COOLDOWN_SECS}
          min={5}
          max={600}
          step={5}
          hint="Mencegah bacaan ragu yang sama tersimpan berulang."
          onCommit={(v) => set({ UNCONFIRMED_COOLDOWN_SECS: v })}
        />
        <div className="border-t pt-4">
          <p className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Notifikasi & integrasi (lanjutan)</p>
        </div>
        <Row
          label="Timeout webhook (detik)"
          display={`${data.WEBHOOK_TIMEOUT_SECS}`}
          value={data.WEBHOOK_TIMEOUT_SECS}
          defaultValue={data.defaults?.WEBHOOK_TIMEOUT_SECS}
          min={1}
          max={60}
          step={1}
          hint="Batas waktu per kirim webhook/notifikasi."
          onCommit={(v) => set({ WEBHOOK_TIMEOUT_SECS: v })}
        />
        <Row
          label="Retry webhook maksimal"
          display={`${data.WEBHOOK_RETRY_MAX}`}
          value={data.WEBHOOK_RETRY_MAX}
          defaultValue={data.defaults?.WEBHOOK_RETRY_MAX}
          min={0}
          max={5}
          step={1}
          hint="Jumlah percobaan ulang untuk webhook (5xx/429/koneksi)."
          onCommit={(v) => set({ WEBHOOK_RETRY_MAX: v })}
        />
        <Row
          label="Timeout gerbang (detik)"
          display={`${data.GATE_TIMEOUT_SECS}`}
          value={data.GATE_TIMEOUT_SECS}
          defaultValue={data.defaults?.GATE_TIMEOUT_SECS}
          min={1}
          max={15}
          step={1}
          hint="Batas waktu perintah buka gerbang (tanpa retry)."
          onCommit={(v) => set({ GATE_TIMEOUT_SECS: v })}
        />
        <Row
          label="Offset zona waktu notifikasi (jam)"
          display={`${data.NOTIFY_TZ_OFFSET_HOURS}`}
          value={data.NOTIFY_TZ_OFFSET_HOURS}
          defaultValue={data.defaults?.NOTIFY_TZ_OFFSET_HOURS}
          min={-12}
          max={14}
          step={1}
          hint="Dipakai untuk format waktu di template notifikasi. Default 7 (WIB)."
          onCommit={(v) => set({ NOTIFY_TZ_OFFSET_HOURS: v })}
        />
        <div className="space-y-3 rounded-md border p-3">
          <label className="flex items-start gap-2 text-sm">
            <input
              type="checkbox"
              className="mt-0.5 h-4 w-4"
              checked={data.RECTIFY_ENABLED}
              onChange={(e) => set({ RECTIFY_ENABLED: e.target.checked })}
            />
            <span>
              <span className="font-medium">Rectification otomatis crop bukti <span className="text-xs font-normal text-muted-foreground">(default: aktif)</span></span>
              <span className="block text-xs text-muted-foreground">
                Membuat crop lurus untuk History setelah hasil utama tersimpan. Tidak mengubah OCR.
              </span>
            </span>
          </label>
          <label className="flex items-start gap-2 text-sm">
            <input
              type="checkbox"
              className="mt-0.5 h-4 w-4"
              checked={data.WEBHOOK_ALLOW_PRIVATE}
              onChange={(e) => set({ WEBHOOK_ALLOW_PRIVATE: e.target.checked })}
            />
            <span>
              <span className="font-medium">Izinkan webhook ke alamat lokal/privat <span className="text-xs font-normal text-muted-foreground">(default: nonaktif)</span></span>
              <span className="block text-xs text-muted-foreground">
                Secara default webhook ke 127.0.0.1/192.168.x ditolak. Aktifkan hanya bila endpoint
                notifikasi berada di jaringan lokal tepercaya.
              </span>
            </span>
          </label>
        </div>

        {save.isError && (
          <div className="flex items-start gap-2 rounded-md border border-destructive/50 bg-destructive/10 p-3 text-xs text-destructive">
            <AlertTriangle className="h-4 w-4 shrink-0" />
            <span>Gagal menyimpan: {(save.error as any)?.response?.data?.error ?? 'coba lagi'}</span>
          </div>
        )}
      </CardContent>
    </Card>
  );
}
