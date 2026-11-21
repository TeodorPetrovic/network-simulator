import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";

const EMPTY = "__empty__";

export type SelectOption = { value: string; label: string };

/** shadcn Select over a flat option list; "" is allowed as a value (shown as the placeholder option). */
export function OptionSelect({ value, onValueChange, options, placeholder, className, ariaLabel, required }: {
  value: string;
  onValueChange: (value: string) => void;
  options: SelectOption[];
  placeholder?: string;
  className?: string;
  ariaLabel?: string;
  required?: boolean;
}) {
  return (
    <Select value={value === "" ? EMPTY : value} onValueChange={(next) => onValueChange(next === EMPTY ? "" : next)} required={required}>
      <SelectTrigger aria-label={ariaLabel} className={className}><SelectValue placeholder={placeholder} /></SelectTrigger>
      <SelectContent>
        {placeholder !== undefined && <SelectItem value={EMPTY}>{placeholder}</SelectItem>}
        {options.map((option) => <SelectItem key={option.value} value={option.value}>{option.label}</SelectItem>)}
      </SelectContent>
    </Select>
  );
}
