import { useEffect, useState, useMemo, useCallback, useRef } from 'react';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { Badge } from '@/components/ui/badge';
import { Activity, History as HistoryIcon, Settings as SettingsIcon, Car, LogOut, Zap, Gauge, Moon, Sun, ScanLine, BarChart3, ClipboardCheck, ChevronDown, UserRound, KeyRound } from 'lucide-react';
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
} from "@/components/ui/alert-dialog"
import { RtspSetupModal } from './components/RtspSetupModal';
import { ChangePasswordDialog } from './components/ChangePasswordDialog';
import { useBranding } from '@/lib/branding';
import CustomActions from './components/CustomActions';
import Diagnostics from './components/Diagnostics';
import CharacterAnnotationWorkspace from './components/CharacterAnnotationWorkspace';
import TrafficView from './components/TrafficView';
import VehicleReviewView from './components/VehicleReviewView';
import { accountMenuLabels, adminNavigationItems, navigationLabels } from '@/lib/navigation-utils';

export default function App() {
  const { isAdmin, isOperator, logout, token, username, mustChangePassword } = useAuthStore();
  const { branding } = useBranding();

  useEffect(() => {
    document.title = branding.title;
  }, [branding.title]);

  const queryClient = useQueryClient();
  const { resolvedTheme, setTheme } = useTheme();
  const isDark = resolvedTheme === 'dark';
  const [activeTab, setActiveTab] = useState('live');
  const [adminOpen, setAdminOpen] = useState(false);
  const adminMenuRef = useRef<HTMLDivElement>(null);
  const [accountOpen, setAccountOpen] = useState(false);
  const [passwordOpen, setPasswordOpen] = useState(false);
  const [logoutOpen, setLogoutOpen] = useState(false);
  const accountMenuRef = useRef<HTMLDivElement>(null);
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

  useEffect(() => {
    if (!adminOpen) return;
    const closeMenu = (event: MouseEvent) => {
      if (!adminMenuRef.current?.contains(event.target as Node)) setAdminOpen(false);
    };
    document.addEventListener('mousedown', closeMenu);
    return () => document.removeEventListener('mousedown', closeMenu);
  }, [adminOpen]);

  useEffect(() => {
    if (!accountOpen) return;
    const closeMenu = (event: MouseEvent) => {
      if (!accountMenuRef.current?.contains(event.target as Node)) setAccountOpen(false);
    };
    document.addEventListener('mousedown', closeMenu);
    return () => document.removeEventListener('mousedown', closeMenu);
  }, [accountOpen]);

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
  const activeAdminItem = adminNavigationItems.find((item) => item.value === activeTab);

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

          <div ref={accountMenuRef} className="relative">
            <Button
              type="button"
              variant="ghost"
              size="sm"
              aria-haspopup="menu"
              aria-expanded={accountOpen}
              onClick={() => setAccountOpen((open) => !open)}
              className="gap-1.5 text-xs sm:text-sm"
            >
              <UserRound className="h-4 w-4" />
              <span className="hidden max-w-28 truncate sm:inline">{username ?? 'Akun'}</span>
              <ChevronDown className={`h-3.5 w-3.5 transition-transform ${accountOpen ? 'rotate-180' : ''}`} />
            </Button>
            {accountOpen && (
              <div role="menu" className="absolute right-0 top-full z-40 mt-2 min-w-52 rounded-lg border bg-popover p-1 text-popover-foreground shadow-lg">
                <div className="border-b px-3 py-2 text-xs text-muted-foreground">
                  Masuk sebagai <span className="font-medium text-foreground">{username ?? 'Akun'}</span>
                </div>
                {!mustChangePassword && (
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => { setAccountOpen(false); setPasswordOpen(true); }}
                    className="flex w-full items-center gap-2 rounded-md px-3 py-2 text-left text-sm hover:bg-muted"
                  >
                    <KeyRound className="h-4 w-4" />
                    {accountMenuLabels.password}
                  </button>
                )}
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => { setAccountOpen(false); setLogoutOpen(true); }}
                  className="flex w-full items-center gap-2 rounded-md px-3 py-2 text-left text-sm text-destructive hover:bg-destructive/10"
                >
                  <LogOut className="h-4 w-4" />
                  {accountMenuLabels.logout}
                </button>
              </div>
            )}
          </div>

          <ChangePasswordDialog
            required={mustChangePassword}
            open={mustChangePassword || passwordOpen}
            onOpenChange={(open) => { if (!mustChangePassword) setPasswordOpen(open); }}
            showTrigger={false}
          />

          <AlertDialog open={logoutOpen} onOpenChange={setLogoutOpen}>
            <AlertDialogContent>
              <AlertDialogHeader>
                <AlertDialogTitle>Keluar dari dashboard?</AlertDialogTitle>
                <AlertDialogDescription>
                  Anda perlu masuk kembali untuk mengakses dashboard dan monitoring live.
                </AlertDialogDescription>
              </AlertDialogHeader>
              <AlertDialogFooter>
                <AlertDialogCancel>Batal</AlertDialogCancel>
                <AlertDialogAction
                  onClick={logout}
                  className="bg-destructive text-white hover:bg-destructive/90"
                >
                  Logout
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

      <Tabs
        value={activeTab}
        onValueChange={(value) => { setActiveTab(value); setAdminOpen(false); }}
        className="space-y-4 sm:space-y-6"
      >
        <div ref={adminMenuRef} className="relative w-full py-1">
          <div className="w-full overflow-x-auto scrollbar-none">
            <div className="flex min-w-max items-center gap-1 rounded-xl bg-muted p-1">
              <TabsList className="flex min-w-max items-center gap-1 bg-transparent p-0 h-auto!">
                <TabsTrigger value="live" className="flex-none gap-1.5 px-3 py-2 text-xs sm:gap-2 sm:text-sm">
                  <Activity className="h-3.5 w-3.5 shrink-0 sm:h-4 sm:w-4" />
                  <span>{navigationLabels.live}</span>
                </TabsTrigger>
                <TabsTrigger value="history" className="flex-none gap-1.5 px-3 py-2 text-xs sm:gap-2 sm:text-sm">
                  <HistoryIcon className="h-3.5 w-3.5 shrink-0 sm:h-4 sm:w-4" />
                  <span>{navigationLabels.history}</span>
                </TabsTrigger>
                <TabsTrigger value="traffic" className="flex-none gap-1.5 px-3 py-2 text-xs sm:gap-2 sm:text-sm">
                  <BarChart3 className="h-3.5 w-3.5 shrink-0 sm:h-4 sm:w-4" />
                  <span>{navigationLabels.traffic}</span>
                </TabsTrigger>
                <span className="mx-1 h-6 w-px shrink-0 bg-border/70" aria-hidden="true" />
                <TabsTrigger value="vehicle-review" className="flex-none gap-1.5 px-3 py-2 text-xs sm:gap-2 sm:text-sm">
                  <ClipboardCheck className="h-3.5 w-3.5 shrink-0 sm:h-4 sm:w-4" />
                  <span>{navigationLabels.vehicleReview}</span>
                </TabsTrigger>
                <TabsTrigger value="allowlist" className="flex-none gap-1.5 px-3 py-2 text-xs sm:gap-2 sm:text-sm">
                  <Car className="h-3.5 w-3.5 shrink-0 sm:h-4 sm:w-4" />
                  <span>{navigationLabels.allowlist}</span>
                </TabsTrigger>
                {isOperator && (
                  <TabsTrigger value="character" className="flex-none gap-1.5 px-3 py-2 text-xs sm:gap-2 sm:text-sm">
                    <ScanLine className="h-3.5 w-3.5 shrink-0 sm:h-4 sm:w-4" />
                    <span>{navigationLabels.character}</span>
                  </TabsTrigger>
                )}
              </TabsList>

              {isAdmin && (
                <div className="relative shrink-0 border-l border-border/70 pl-1">
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    aria-haspopup="menu"
                    aria-expanded={adminOpen}
                    onClick={() => setAdminOpen((open) => !open)}
                    className={`gap-1.5 px-3 py-2 text-xs sm:text-sm ${activeAdminItem ? 'bg-background text-foreground shadow-sm' : 'text-foreground/60'}`}
                  >
                    <SettingsIcon className="h-3.5 w-3.5 shrink-0 sm:h-4 sm:w-4" />
                    <span>{activeAdminItem ? `Admin · ${activeAdminItem.label}` : 'Admin'}</span>
                    <ChevronDown className={`h-3.5 w-3.5 transition-transform ${adminOpen ? 'rotate-180' : ''}`} />
                  </Button>
                </div>
              )}
            </div>
          </div>

          {isAdmin && adminOpen && (
            <div role="menu" className="absolute right-1 top-full z-50 mt-1 min-w-48 rounded-lg border bg-popover p-1 text-popover-foreground shadow-lg">
              {adminNavigationItems.map((item) => {
                const Icon = item.value === 'actions' ? Zap : item.value === 'diagnostics' ? Gauge : SettingsIcon;
                return (
                  <button
                    key={item.value}
                    type="button"
                    role="menuitem"
                    onClick={() => { setActiveTab(item.value); setAdminOpen(false); }}
                    className={`flex w-full items-center gap-2 rounded-md px-3 py-2 text-left text-sm hover:bg-muted ${activeTab === item.value ? 'bg-muted font-medium' : ''}`}
                  >
                    <Icon className="h-4 w-4" />
                    {item.label}
                  </button>
                );
              })}
            </div>
          )}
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