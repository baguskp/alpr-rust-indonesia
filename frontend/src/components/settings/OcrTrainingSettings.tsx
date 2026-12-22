import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { GraduationCap, Loader2, Upload, RefreshCw, Download } from 'lucide-react';

import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Button } from '@/components/ui/button';
import { Badge } from '@/components/ui/badge';
import { AXIOS_INSTANCE } from '@/lib/rust_api/custom-axios';
import { getErrorMessage } from '@/src/main';

const MODELS_KEY = ['ocr-models'];
const RESTART_REFRESH_MS = 9000;

interface ModelItem {
  id: string;
  label: string;
  model: string;
  active: boolean;
  onnx_bytes: number;
  dict_ok: boolean;
}

export default function OcrTrainingSettings() {
  const queryClient = useQueryClient();
  const {
    data: modelsData,
    isFetching: modelsFetching,
    error: modelsError,
    refetch: refreshModels,
  } = useQuery({
    queryKey: MODELS_KEY,
    queryFn: () =>
      AXIOS_INSTANCE.get<{ active_model: string; items: ModelItem[] }>('/api/ocr-train/models').then(
        (r) => r.data,
      ),
    refetchInterval: 5000,
    meta: { suppressToast: true },
  });

  const invalidateModels = () => {
    window.setTimeout(() => {
      queryClient.invalidateQueries({ queryKey: MODELS_KEY });
    }, RESTART_REFRESH_MS);
  };

  const selectModel = useMutation({
    mutationFn: (id: string) =>
      AXIOS_INSTANCE.post<{ message?: string }>('/api/ocr-train/models/select', { id }).then(
        (r) => r.data,
      ),
    onSuccess: invalidateModels,
  });

  const downloadModel = async (id: string, kind: 'onnx' | 'dict', filename: string) => {
    const res = await AXIOS_INSTANCE.get(`/api/ocr-train/models/${id}/${kind}`, {
      responseType: 'blob',
    });
    const url = URL.createObjectURL(res.data as Blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = filename;
    a.click();
    URL.revokeObjectURL(url);
  };

  const [packBusy, setPackBusy] = useState(false);
  const [packError, setPackError] = useState<string | null>(null);
  const downloadTrainerPack = async () => {
    setPackBusy(true);
    setPackError(null);
    try {
      const res = await AXIOS_INSTANCE.get('/api/ocr-train/trainer-pack', { responseType: 'blob' });
      const url = URL.createObjectURL(res.data as Blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = 'trainer_pack.zip';
      a.click();
      URL.revokeObjectURL(url);
    } catch (e) {
      setPackError(getErrorMessage(e));
    } finally {
      setPackBusy(false);
    }
  };

  const [onnxFile, setOnnxFile] = useState<File | null>(null);
  const [dictFile, setDictFile] = useState<File | null>(null);
  const upload = useMutation({
    mutationFn: async () => {
      if (!onnxFile || !dictFile) throw new Error('Pilih file model .onnx dan file dict (.txt) dulu');
      const onnx_base64 = await new Promise<string>((resolve, reject) => {
        const rd = new FileReader();
        rd.onload = () => resolve(String(rd.result).split(',')[1] ?? '');
        rd.onerror = () => reject(rd.error);
        rd.readAsDataURL(onnxFile);
      });
      const dict = await dictFile.text();
      return AXIOS_INSTANCE.post<{ message?: string }>('/api/ocr-train/upload-model', {
        onnx_base64,
        dict,
      }).then((r) => r.data);
    },
    onSuccess: invalidateModels,
  });

  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <GraduationCap size={18} />
          Pelatihan Model OCR
        </CardTitle>
        <CardDescription>
          Latih model di PC/GPU host secara offline memakai paket trainer dan dataset History,
          lalu unggah model ONNX hasil latihan atau pilih dari katalog model yang tersedia.
          Pemilihan model akan me-restart backend.
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-4">
        {/* Paket trainer untuk alur kandidat offline */}
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border p-3 text-xs">
          <span className="text-muted-foreground">
            <b className="text-foreground">Paket trainer (.zip)</b> berisi skrip alur kandidat
            History (prepare/run/finalize), benchmark crop, generator dataset sintetis, 2 font
            plat, dan panduan. Data History tidak disertakan — ekspor sendiri dari History.
          </span>
          <Button
            size="sm"
            variant="outline"
            className="gap-1.5 shrink-0"
            disabled={packBusy}
            onClick={downloadTrainerPack}
          >
            {packBusy ? (
              <Loader2 className="h-4 w-4 animate-spin" />
            ) : (
              <Download className="h-4 w-4" />
            )}
            Unduh trainer_pack.zip
          </Button>
        </div>
        {packError && <p className="text-xs text-destructive">{packError}</p>}

        {/* Daftar model tersedia: pilih / unduh */}
        <div className="space-y-2 rounded-md border p-3">
          <div className="flex items-center justify-between gap-2">
            <p className="text-sm font-medium">Model OCR tersedia</p>
            <Button
              size="sm"
              variant="outline"
              className="h-7 gap-1.5 px-2 text-[11px]"
              disabled={modelsFetching}
              onClick={() => { void refreshModels(); }}
            >
              {modelsFetching ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <RefreshCw className="h-3.5 w-3.5" />}
              Segarkan daftar
            </Button>
          </div>
          <p className="text-xs text-muted-foreground">
            Model yang dibundel di image Docker, model unggahan, dan kandidat di folder data. Bisa
            diunduh (.onnx + dict) atau dipilih untuk dipakai — pemilihan me-restart backend.
          </p>
          {modelsError && <p className="text-xs text-destructive">{getErrorMessage(modelsError)}</p>}
          <div className="space-y-1.5">
            {(modelsData?.items ?? []).map((m) => (
              <div
                key={m.id}
                className="flex flex-wrap items-center justify-between gap-2 rounded-md border px-3 py-2 text-xs"
              >
                <div className="min-w-0">
                  <p className="flex flex-wrap items-center gap-2 font-medium">
                    {m.label}
                    {m.active && (
                      <Badge
                        variant="outline"
                        className="border-transparent bg-emerald-500/15 text-[10px] text-emerald-600 dark:text-emerald-400"
                      >
                        aktif
                      </Badge>
                    )}
                  </p>
                  <p className="text-[11px] text-muted-foreground">
                    <code>{m.model}</code> · {(m.onnx_bytes / 1e6).toFixed(1)} MB
                  </p>
                </div>
                <div className="flex flex-wrap items-center gap-1.5">
                  <Button
                    size="sm"
                    variant="outline"
                    className="h-7 px-2 text-[11px]"
                    disabled={m.onnx_bytes === 0}
                    onClick={() => downloadModel(m.id, 'onnx', m.model.split('/').pop() || 'model.onnx')}
                  >
                    Unduh ONNX
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    className="h-7 px-2 text-[11px]"
                    disabled={!m.dict_ok}
                    onClick={() => downloadModel(m.id, 'dict', 'charset_nospace.txt')}
                  >
                    Unduh dict
                  </Button>
                  {!m.active && (
                    <Button
                      size="sm"
                      variant="outline"
                      className="h-7 px-2 text-[11px]"
                      disabled={selectModel.isPending}
                      onClick={() => {
                        if (
                          window.confirm(
                            `Pakai "${m.label}"? Backend akan restart otomatis (~5-10 dtk).`,
                          )
                        ) {
                          selectModel.mutate(m.id);
                        }
                      }}
                    >
                      Pakai model ini
                    </Button>
                  )}
                </div>
              </div>
            ))}
          </div>
          {selectModel.data?.message && (
            <p className="text-xs text-emerald-600 dark:text-emerald-400">
              {selectModel.data.message}
            </p>
          )}
          {selectModel.error && (
            <p className="text-xs text-destructive">{getErrorMessage(selectModel.error)}</p>
          )}
        </div>

        {/* Unggah model dari komputer ini */}
        <div className="space-y-2 rounded-md border p-3">
          <p className="text-sm font-medium">Unggah model dari komputer ini (.onnx + dict)</p>
          <p className="text-xs text-muted-foreground">
            Unggah hasil training dari PC/GPU host atau komputer lain: pilih file{' '}
            <code>rec_plat.onnx</code> dan <code>charset_nospace.txt</code>. Backend menyimpan ke{' '}
            <code>/app/data/models</code>, menyimpan setelan, lalu restart otomatis.
          </p>
          <div className="flex flex-col gap-2 sm:flex-row">
            <label className="flex flex-1 items-center gap-2 rounded-md border px-2 py-1.5 text-xs">
              <span className="w-10 shrink-0 text-muted-foreground">Model</span>
              <input
                type="file"
                accept=".onnx"
                onChange={(e) => setOnnxFile(e.target.files?.[0] ?? null)}
                className="w-full text-xs"
              />
            </label>
            <label className="flex flex-1 items-center gap-2 rounded-md border px-2 py-1.5 text-xs">
              <span className="w-10 shrink-0 text-muted-foreground">Dict</span>
              <input
                type="file"
                accept=".txt"
                onChange={(e) => setDictFile(e.target.files?.[0] ?? null)}
                className="w-full text-xs"
              />
            </label>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <Button
              size="sm"
              variant="outline"
              className="gap-1.5"
              disabled={!onnxFile || !dictFile || upload.isPending}
              onClick={() => {
                if (
                  window.confirm(
                    'Unggah & pasang model ini ke backend? Backend akan restart otomatis (~5-10 detik).',
                  )
                ) {
                  upload.mutate();
                }
              }}
            >
              {upload.isPending ? (
                <Loader2 className="h-4 w-4 animate-spin" />
              ) : (
                <Upload className="h-4 w-4" />
              )}
              Unggah &amp; pasang model
            </Button>
            {upload.data?.message && (
              <span className="text-xs text-emerald-600 dark:text-emerald-400">{upload.data.message}</span>
            )}
            {upload.error && (
              <span className="text-xs text-destructive">{getErrorMessage(upload.error)}</span>
            )}
          </div>
        </div>
      </CardContent>
    </Card>
  );
}
