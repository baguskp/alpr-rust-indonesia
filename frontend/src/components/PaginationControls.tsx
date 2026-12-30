import { useEffect } from 'react';
import { ChevronLeft, ChevronRight, ChevronsLeft, ChevronsRight } from 'lucide-react';

import { Button } from '@/components/ui/button';
import { paginationRange } from '@/lib/pagination-utils';

const DEFAULT_PAGE_SIZES = [10, 25, 50, 100] as const;

export default function PaginationControls({
  page,
  total,
  totalPages,
  perPage,
  isBusy = false,
  isError = false,
  onPageChange,
  onPerPageChange,
}: {
  page: number;
  total: number;
  totalPages?: number;
  perPage: number;
  isBusy?: boolean;
  isError?: boolean;
  onPageChange: (page: number) => void;
  onPerPageChange: (perPage: number) => void;
}) {
  const range = paginationRange(page, perPage, total);
  const lastPage = Math.max(totalPages ?? range.totalPages, 1);
  const currentPage = Math.min(range.page, lastPage);

  useEffect(() => {
    if (!isBusy && !isError && page !== currentPage) onPageChange(currentPage);
  }, [currentPage, isBusy, isError, onPageChange, page]);

  return (
    <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
      <div className="flex flex-wrap items-center gap-3 text-xs text-muted-foreground sm:text-sm">
        <span>Menampilkan {range.start}–{range.end} dari {total} baris</span>
        <label className="inline-flex items-center gap-2">
          <span>Baris</span>
          <select
            value={perPage}
            onChange={(event) => onPerPageChange(Number(event.target.value))}
            className="h-8 rounded-md border border-input bg-background px-2 text-xs text-foreground"
            aria-label="Jumlah baris per halaman"
            disabled={isBusy}
          >
            {DEFAULT_PAGE_SIZES.map((size) => <option key={size} value={size}>{size}</option>)}
          </select>
          <span>/ halaman</span>
        </label>
      </div>
      <div className="flex items-center gap-1 sm:gap-2">
        <Button
          variant="outline"
          size="sm"
          className="h-8 w-8 p-0 sm:h-9 sm:w-auto sm:px-3"
          onClick={() => onPageChange(1)}
          disabled={currentPage <= 1 || isBusy || isError}
          title="Halaman pertama"
          aria-label="Halaman pertama"
        >
          <ChevronsLeft className="h-4 w-4" />
        </Button>
        <Button
          variant="outline"
          size="sm"
          className="h-8 w-8 p-0 sm:h-9 sm:w-auto sm:px-3"
          onClick={() => onPageChange(currentPage - 1)}
          disabled={currentPage <= 1 || isBusy || isError}
          title="Halaman sebelumnya"
          aria-label="Halaman sebelumnya"
        >
          <ChevronLeft className="h-4 w-4" />
        </Button>
        <span className="whitespace-nowrap px-1 text-xs font-medium sm:px-2 sm:text-sm">
          Halaman {currentPage} dari {lastPage}
        </span>
        <Button
          variant="outline"
          size="sm"
          className="h-8 w-8 p-0 sm:h-9 sm:w-auto sm:px-3"
          onClick={() => onPageChange(currentPage + 1)}
          disabled={currentPage >= lastPage || isBusy || isError}
          title="Halaman berikutnya"
          aria-label="Halaman berikutnya"
        >
          <ChevronRight className="h-4 w-4" />
        </Button>
        <Button
          variant="outline"
          size="sm"
          className="h-8 w-8 p-0 sm:h-9 sm:w-auto sm:px-3"
          onClick={() => onPageChange(lastPage)}
          disabled={currentPage >= lastPage || isBusy || isError}
          title="Halaman terakhir"
          aria-label="Halaman terakhir"
        >
          <ChevronsRight className="h-4 w-4" />
        </Button>
      </div>
    </div>
  );
}
