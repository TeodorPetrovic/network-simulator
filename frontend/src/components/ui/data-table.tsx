import * as React from "react"
import {
  getCoreRowModel,
  getPaginationRowModel,
  getSortedRowModel,
  useReactTable,
  type ColumnDef,
  type SortingState,
} from "@tanstack/react-table"
import { ArrowDownIcon, ArrowUpDownIcon, ArrowUpIcon, ChevronLeftIcon, ChevronRightIcon } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"

/** Header button for a sortable column: `header: ({ column }) => <SortHeader column={column}>Name</SortHeader>`. */
/** Render a column def as a plain function call, so inline (non-memoised) columns do not remount their cells. */
function render<P>(def: unknown, props: P): React.ReactNode {
  return typeof def === "function" ? (def as (p: P) => React.ReactNode)(props) : (def as React.ReactNode)
}

/**
 * A column with `meta.className: "w-full max-w-0"` stretches into the remaining width and truncates
 * long cells. `max-w-0` alone lets auto table layout collapse that column to its icon when the other
 * columns need more room than the viewport, so pair it with a readable minimum and let the table
 * scroll horizontally instead.
 */
function columnClassName(meta: unknown): string | undefined {
  const className = (meta as { className?: string } | undefined)?.className
  if (!className) return undefined
  if (!/(^|\s)max-w-0(\s|$)/.test(className) || /(^|\s)min-w-/.test(className)) return className
  return `${className} min-w-56`
}

export function SortHeader({ column, children }: { column: { getIsSorted: () => false | "asc" | "desc"; toggleSorting: (desc?: boolean) => void }; children: React.ReactNode }) {
  const sorted = column.getIsSorted()
  return (
    <Button variant="ghost" size="sm" className="-ml-2.5 font-medium" onClick={() => column.toggleSorting(sorted === "asc")}>
      {children}
      {sorted === "asc" ? <ArrowUpIcon /> : sorted === "desc" ? <ArrowDownIcon /> : <ArrowUpDownIcon className="opacity-40" />}
    </Button>
  )
}

export function DataTable<TData>({
  columns,
  data,
  pageSize = 10,
  initialSorting = [],
  loading = false,
  loadingMessage = "Loading…",
  emptyMessage = "No results.",
  getRowId,
  bordered = true,
}: {
  columns: ColumnDef<TData, any>[]
  data: TData[]
  pageSize?: number
  initialSorting?: SortingState
  loading?: boolean
  loadingMessage?: string
  emptyMessage?: React.ReactNode
  getRowId?: (row: TData) => string
  bordered?: boolean
}) {
  const [sorting, setSorting] = React.useState<SortingState>(initialSorting)
  const table = useReactTable({
    data,
    columns,
    state: { sorting },
    onSortingChange: setSorting,
    getRowId,
    getCoreRowModel: getCoreRowModel(),
    getSortedRowModel: getSortedRowModel(),
    getPaginationRowModel: getPaginationRowModel(),
    initialState: { pagination: { pageSize } },
  })
  const rows = table.getRowModel().rows
  const pages = table.getPageCount()
  return (
    <div className={bordered ? "overflow-hidden rounded-lg border" : "overflow-hidden"}>
      <Table>
        <TableHeader>
          {table.getHeaderGroups().map((group) => (
            <TableRow key={group.id}>
              {group.headers.map((header) => (
                <TableHead key={header.id} className={columnClassName(header.column.columnDef.meta)}>
                  {header.isPlaceholder ? null : render(header.column.columnDef.header, header.getContext())}
                </TableHead>
              ))}
            </TableRow>
          ))}
        </TableHeader>
        <TableBody>
          {loading ? (
            <TableRow><TableCell colSpan={columns.length} className="py-10 text-center text-muted-foreground">{loadingMessage}</TableCell></TableRow>
          ) : rows.length ? rows.map((row) => (
            <TableRow key={row.id}>
              {row.getVisibleCells().map((cell) => (
                <TableCell key={cell.id} className={columnClassName(cell.column.columnDef.meta)}>
                  {render(cell.column.columnDef.cell, cell.getContext())}
                </TableCell>
              ))}
            </TableRow>
          )) : (
            <TableRow><TableCell colSpan={columns.length} className="py-10 text-center text-muted-foreground">{emptyMessage}</TableCell></TableRow>
          )}
        </TableBody>
      </Table>
      {pages > 1 && (
        <div className="flex items-center justify-between gap-3 border-t px-3 py-2 text-xs text-muted-foreground">
          <span>{data.length} rows · page {table.getState().pagination.pageIndex + 1} of {pages}</span>
          <div className="flex gap-1">
            <Button variant="outline" size="icon-sm" aria-label="Previous page" disabled={!table.getCanPreviousPage()} onClick={() => table.previousPage()}><ChevronLeftIcon /></Button>
            <Button variant="outline" size="icon-sm" aria-label="Next page" disabled={!table.getCanNextPage()} onClick={() => table.nextPage()}><ChevronRightIcon /></Button>
          </div>
        </div>
      )}
    </div>
  )
}
