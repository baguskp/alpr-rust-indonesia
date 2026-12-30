import { useEffect, useState, useMemo, useCallback, useRef } from 'react';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { Badge } from '@/components/ui/badge';
import { Activity, History as HistoryIcon, Settings as SettingsIcon, Car, LogOut, Zap, Gauge, Moon, Sun, ScanLine, BarChart3, ClipboardCheck } from 'lucide-react';
import { useTheme } from 'next-themes';
import { useQueryClient } from '@tanstack/react-query';

import {
  useGetHistoryHandler,
  getGetHistoryHandlerQueryKey,
  type PlateRead,
  type PaginatedHistoryResponse,
} from '@/lib/rust_api/schema';

// Import divided components
import LiveView from './components/LiveView';
import History from './components/History';
import Allowlist from './components/Allowlist';
import Settings from './components/Settings';
import { LoginModal } from './components/LoginModal';
import { useAuthStore } from './store/useAuthStore';
import { Button } from '@/components/ui/button';
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@/components/ui/alert-dialog"
import { RtspSetupModal } from './components/RtspSetupModal';
import { ChangePasswordDialog } from './components/ChangePasswordDialog';
import { useBranding } from '@/lib/branding';
import CustomActions from './components/CustomActions';
import Diagnostics from './components/Diagnostics';
import CharacterAnnotationWorkspace from './components/CharacterAnnotationWorkspace';
import TrafficView from './components/TrafficView';
import VehicleReviewView from './components/VehicleReviewView';

export default function App() {
  const { isAdmin, isOperator, logout, token, mustChangePassword } = useAuthStore();
  const { branding } = useBranding();

  useEffect(() => {
    document.title = branding.title;
  }, [branding.title]);
  const queryClient = useQueryClient();
  const { resolvedTheme, setTheme } = useTheme();
  const isDark = resolvedTheme === 'dark';
  const [status, setStatus] = useState<'Connected' | 'Disconnected' | 'Error' | 'Reconnecting'>('Disconnected');

  const [page, setPage] = useState(1);
  const [search, setSearch] = useState('');
  const [cameraFilter, setCameraFilter] = useState<string>('');
  const [dateFrom, setDateFrom] = useState('');
  const [dateTo, setDateTo] = useState('');
  const [statusFilter, setStatusFilter] = useState('');
  const [anomalyCategoryFilter, setAnomalyCategoryFilter] = useState('');
  const [minConfidence, setMinConfidence] = useState('');
  const [maxConfidence, setMaxConfidence] = useState('');
  const [historySort, setHistorySort] = useState('time_desc');
  const [perPage, setPerPage] = useState(10);

  const handleSearchChange = useCallback((newSearch: string) => {
    setSearch(newSearch);
    setPage(1);
  }, []);

  const queryParams = useMemo(
    () => ({
      page,
      per_page: perPage,
      plate: search ? search : undefined,
      camera_id: cameraFilter ? Number(cameraFilter) : undefined,
      from: dateFrom || undefined,
      to: dateTo || undefined,
      status: statusFilter || undefined,
      anomaly_category_id:
        anomalyCategoryFilter === 'all'
          ? 0
          : anomalyCategoryFilter
            ? Number(anomalyCategoryFilter)
            : undefined,
      min_confidence:
        minConfidence !== '' && !Number.isNaN(Number(minConfidence))
          ? Number(minConfidence) / 100
          : undefined,
      max_confidence:
        maxConfidence !== '' && !Number.isNaN(Number(maxConfidence))
          ? Number(maxConfidence) / 100
          : undefined,
      sort: historySort,
    }),
    [page, perPage, search, cameraFilter, dateFrom, dateTo, statusFilter, anomalyCategoryFilter, minConfidence, maxConfidence, historySort]
  );

  const historyQueryKey = useMemo(() => {
    return typeof getGetHistoryHandlerQueryKey === 'function'
      ? getGetHistoryHandlerQueryKey(queryParams)
      : ['history', queryParams];
  }, [queryParams]);

  const historyQueryKeyRef = useRef(historyQueryKey);
  useEffect(() => {
    historyQueryKeyRef.current = historyQueryKey;
  }, [historyQueryKey]);

  const {
    data: historyResponse,
    isLoading,
    isFetching,
    isError,
    refetch: refetchHistory,
  } = useGetHistoryHandler(queryParams, {
    query: {
      placeholderData: (previousData) => previousData,
    },
  });

  const plates = historyResponse?.items ?? [];
  const totalPages = historyResponse?.total_pages ?? 1;
  const total = historyResponse?.total ?? 0;

  useEffect(() => {
    let ws: WebSocket | null = null;
    let timeoutId: ReturnType<typeof setTimeout> | null = null;
    let isUnmounted = false;
    let retryCount = 0;

    const connect = () => {
      if (isUnmounted) return;
      
      if (!token) {
        console.error('Cannot connect to WebSocket: No authentication token found.');
        setStatus('Error');
        return;
      }

      const wsProtocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
      
      // 2. Append the token as a query parameter (encodeURIComponent ensures safety)
      const wsUrl = `${wsProtocol}//${window.location.hostname}:${window.location.port}/api/ws?token=${encodeURIComponent(token)}`;
      
      ws = new WebSocket(wsUrl);

      ws.onopen = () => {
        if (isUnmounted) return;
        setStatus('Connected');
        retryCount = 0; // Reset retry counter on successful connection
      };

      ws.onclose = () => {
        if (isUnmounted) return;
        setStatus('Disconnected');
        scheduleReconnect();
      };

      ws.onerror = () => {
        if (isUnmounted) return;
        setStatus('Error');
      };

      ws.onmessage = (event) => {
        if (isUnmounted) return;
        try {
          const message = JSON.parse(event.data) as { type?: string; data?: unknown };
          if (message.type === 'detection') return;
          if (message.type === 'traffic_crossing') {
            void queryClient.invalidateQueries({ queryKey: ['traffic'] });
            return;
          }
          const newRead = message as PlateRead;
          if (!newRead.plate || !newRead.timestamp) return;
          queryClient.setQueryData<PaginatedHistoryResponse>(historyQueryKeyRef.current, (oldData) => {
            if (!oldData) return oldData;
            return {
              ...oldData,
              items: [newRead, ...oldData.items.slice(0, oldData.per_page - 1)],
              total: oldData.total + 1,
              total_pages: Math.ceil((oldData.total + 1) / oldData.per_page),
            };
          });
        } catch (err) {
          console.error('Failed to parse incoming WebSocket message:', err);
        }
      };
    };

    const scheduleReconnect = () => {
      // Exponential backoff: 1s, 2s, 4s, 8s, up to 10s max delay
      const delay = Math.min(1000 * Math.pow(2, retryCount), 10000);
      retryCount++;

      setStatus('Reconnecting');
      timeoutId = setTimeout(() => {
        connect();
      }, delay);
    };

    connect();

    return () => {
      isUnmounted = true;
      if (timeoutId) clearTimeout(timeoutId);
      if (ws) {
        ws.onopen = null;
        ws.onclose = null;
        ws.onerror = null;
        ws.onmessage = null;
        ws.close();
      }
    };
  }, [queryClient, token]);

  return (
    <div className="container mx-auto px-4 py-4 sm:px-6 sm:py-8 space-y-4 sm:space-y-8 max-w-7xl">
      <LoginModal />
      <RtspSetupModal />

      {/* Responsive Header */}
      <header className="flex flex-col sm:flex-row sm:items-center justify-between gap-4 pb-4 sm:pb-6 border-b">
        {/* Title & Icon */}
        <div className="flex items-center gap-3 sm:gap-4">
          <div className="flex h-9 w-9 sm:h-11 sm:w-11 items-center justify-center overflow-hidden rounded-lg bg-primary/10 text-primary shrink-0">
            {branding.logo_url ? (
              <img src={branding.logo_url} alt="Logo" className="h-full w-full object-contain" />
            ) : (
              <Car className="w-5 h-5 sm:w-6 sm:h-6" />
            )}
          </div>
          <div>
            <h1 className="text-xl sm:text-2xl md:text-3xl font-bold tracking-tight">{branding.title}</h1>
            <p className="text-xs sm:text-sm text-muted-foreground">{branding.subtitle}</p>
          </div>
        </div>

        {/* Status & Actions */}
        <div className="flex items-center justify-between sm:justify-end gap-3 sm:gap-4 border-t sm:border-0 pt-3 sm:pt-0">
          <div className="flex items-center gap-2">
            <span className="text-xs sm:text-sm font-medium text-muted-foreground">System Status</span>
            <Badge variant={status === 'Connected' ? 'default' : status === 'Reconnecting' ? 'outline' : 'destructive'} className="text-xs">
              {status === 'Connected' ? 'Live' : status}
            </Badge>
          </div>

          <Button
            variant="ghost"
            size="sm"
            className="text-muted-foreground hover:text-foreground gap-1.5 text-xs sm:text-sm shrink-0"
            title={isDark ? 'Mode terang' : 'Mode gelap'}
            onClick={() => setTheme(isDark ? 'light' : 'dark')}
          >
            {isDark ? <Sun className="w-4 h-4" /> : <Moon className="w-4 h-4" />}
            <span className="hidden sm:inline">{isDark ? 'Terang' : 'Gelap'}</span>
          </Button>

          <ChangePasswordDialog required={mustChangePassword} />

          {/* Logout Confirmation Dialog */}
          <AlertDialog>
            <AlertDialogTrigger>
              <Button
                variant="ghost"
                size="sm"
                className="text-muted-foreground hover:text-foreground gap-1.5 text-xs sm:text-sm shrink-0"
              >
                <LogOut className="w-4 h-4" />
                <span className="hidden sm:inline">Logout</span>
              </Button>
            </AlertDialogTrigger>
            <AlertDialogContent>
              <AlertDialogHeader>
                <AlertDialogTitle>Are you sure you want to log out?</AlertDialogTitle>
                <AlertDialogDescription>
                  You will need to sign in again to access the dashboard and live monitoring.
                </AlertDialogDescription>
              </AlertDialogHeader>
              <AlertDialogFooter>
                <AlertDialogCancel>Cancel</AlertDialogCancel>
                <AlertDialogAction 
                  onClick={logout}
                  className="bg-destructive text-white hover:bg-destructive/90"
                >
                  Log out
                </AlertDialogAction>
              </AlertDialogFooter>
            </AlertDialogContent>
          </AlertDialog>
        </div>
      </header>

      {mustChangePassword && (
        <div className="mb-4 rounded-md border border-amber-500/50 bg-amber-500/10 px-4 py-3 text-sm text-amber-700 dark:text-amber-400">
          <b>Password sementara masih dipakai.</b> Ganti password melalui tombol <b>Password</b> sebelum melakukan perubahan.
        </div>
      )}

      {/* Responsive Scrollable / Adaptive Tabs */}
      <Tabs defaultValue="live" className="space-y-4 sm:space-y-6">
        <div className="w-full overflow-x-auto py-1 scrollbar-none">
          {/* h-auto! wajib: varian group-data-horizontal/tabs:h-8 di tabs.tsx lebih
              spesifik dari h-auto, sehingga tanpa ! tinggi list terkunci 32px dan
              trigger (39px) terpotong oleh overflow-x-auto di wrapper ini. */}
          <TabsList className={`w-full grid ${isAdmin ? 'grid-cols-4 sm:grid-cols-9' : isOperator ? 'grid-cols-3 sm:grid-cols-6' : 'grid-cols-3 sm:grid-cols-5'} h-auto! p-1 gap-0.5 sm:gap-1`}>
            <TabsTrigger value="live" className="gap-1.5 sm:gap-2 py-2 px-2 sm:px-3 text-xs sm:text-sm">
              <Activity className="w-3.5 h-3.5 sm:w-4 sm:h-4 shrink-0" />
              <span className="truncate">Live View</span>
            </TabsTrigger>
            <TabsTrigger value="history" className="gap-1.5 sm:gap-2 py-2 px-2 sm:px-3 text-xs sm:text-sm">
              <HistoryIcon className="w-3.5 h-3.5 sm:w-4 sm:h-4 shrink-0" />
              <span className="truncate">History</span>
            </TabsTrigger>
            <TabsTrigger value="traffic" className="gap-1.5 sm:gap-2 py-2 px-2 sm:px-3 text-xs sm:text-sm">
              <BarChart3 className="w-3.5 h-3.5 sm:w-4 sm:h-4 shrink-0" />
              <span className="truncate">Traffic</span>
            </TabsTrigger>
            <TabsTrigger value="vehicle-review" className="gap-1.5 sm:gap-2 py-2 px-2 sm:px-3 text-xs sm:text-sm">
              <ClipboardCheck className="w-3.5 h-3.5 sm:w-4 sm:h-4 shrink-0" />
              <span className="truncate">Verifikasi Kendaraan</span>
            </TabsTrigger>
            <TabsTrigger value="allowlist" className="gap-1.5 sm:gap-2 py-2 px-2 sm:px-3 text-xs sm:text-sm">
              <Car className="w-3.5 h-3.5 sm:w-4 sm:h-4 shrink-0" />
              <span className="truncate">Allowlist</span>
            </TabsTrigger>
            {isOperator && (
              <TabsTrigger value="character" className="gap-1.5 sm:gap-2 py-2 px-2 sm:px-3 text-xs sm:text-sm">
                <ScanLine className="w-3.5 h-3.5 sm:w-4 sm:h-4 shrink-0" />
                <span className="truncate">Character Review</span>
              </TabsTrigger>
            )}
            {isAdmin && (
              <TabsTrigger value="actions" className="gap-1.5 sm:gap-2 py-2 px-2 sm:px-3 text-xs sm:text-sm">
                <Zap className="w-3.5 h-3.5 sm:w-4 sm:h-4 shrink-0" />
                <span className="truncate">Actions</span>
              </TabsTrigger>
            )}
            {isAdmin && (
              <TabsTrigger value="diagnostics" className="gap-1.5 sm:gap-2 py-2 px-2 sm:px-3 text-xs sm:text-sm">
                <Gauge className="w-3.5 h-3.5 sm:w-4 sm:h-4 shrink-0" />
                <span className="truncate">Diagnostics</span>
              </TabsTrigger>
            )}
            {isAdmin && (
              <TabsTrigger value="settings" className="gap-1.5 sm:gap-2 py-2 px-2 sm:px-3 text-xs sm:text-sm">
                <SettingsIcon className="w-3.5 h-3.5 sm:w-4 sm:h-4 shrink-0" />
                <span className="truncate">Settings</span>
              </TabsTrigger>
            )}
          </TabsList>
        </div>

        <TabsContent value="live">
          <LiveView
            recentPlates={plates.slice(0, 5)}
            isLoading={isLoading}
            isError={isError}
            onReload={refetchHistory}
          />
        </TabsContent>
        <TabsContent value="history">
          <History
            plates={plates}
            cameraFilter={cameraFilter}
            onCameraFilterChange={(v) => {
              setCameraFilter(v);
              setPage(1);
            }}
            dateFrom={dateFrom}
            dateTo={dateTo}
            statusFilter={statusFilter}
            onStatusFilterChange={(v) => {
              setStatusFilter(v);
              setPage(1);
            }}
            anomalyCategoryFilter={anomalyCategoryFilter}
            onAnomalyCategoryFilterChange={(v) => {
              setAnomalyCategoryFilter(v);
              setPage(1);
            }}
            minConfidence={minConfidence}
            onMinConfidenceChange={(v) => {
              setMinConfidence(v);
              setPage(1);
            }}
            maxConfidence={maxConfidence}
            sort={historySort}
            onSortChange={(v) => { setHistorySort(v); setPage(1); }}
            onMaxConfidenceChange={(v) => {
              setMaxConfidence(v);
              setPage(1);
            }}
            onDateFromChange={(v) => {
              setDateFrom(v);
              setPage(1);
            }}
            onDateToChange={(v) => {
              setDateTo(v);
              setPage(1);
            }}
            page={page}
            totalPages={totalPages}
            total={total}
            perPage={perPage}
            search={search}
            onSearchChange={handleSearchChange}
            onPageChange={setPage}
            onPerPageChange={(value) => { setPerPage(value); setPage(1); }}
            isLoading={isLoading}
            isFetching={isFetching}
            isError={isError}
            onReload={refetchHistory}
            canOperate={isOperator}
          />
        </TabsContent>
        <TabsContent value="traffic">
          <TrafficView />
        </TabsContent>
        <TabsContent value="vehicle-review">
          <VehicleReviewView />
        </TabsContent>
        <TabsContent value="allowlist">
          <Allowlist readOnly={!isOperator} />
        </TabsContent>
        {isOperator && (
          <TabsContent value="character">
            <CharacterAnnotationWorkspace />
          </TabsContent>
        )}
        {isAdmin && (
          <TabsContent value="actions">
            <CustomActions />
          </TabsContent>
        )}
        {isAdmin && (
          <TabsContent value="diagnostics">
            <Diagnostics />
          </TabsContent>
        )}
        {isAdmin && (
        <TabsContent value="settings">
          <Settings />
        </TabsContent>
        )}
      </Tabs>
    </div>
  );
}