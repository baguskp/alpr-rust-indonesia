export function paginationRange(page: number, perPage: number, total: number) {
  const safePerPage = Math.max(1, perPage);
  const safeTotal = Math.max(0, total);
  const totalPages = Math.max(1, Math.ceil(safeTotal / safePerPage));
  const safePage = Math.min(Math.max(1, page), totalPages);
  return {
    page: safePage,
    totalPages,
    start: safeTotal === 0 ? 0 : (safePage - 1) * safePerPage + 1,
    end: Math.min(safePage * safePerPage, safeTotal),
  };
}
