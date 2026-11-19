import { en } from '../strings/en';

/** A value with its unit, always: a value without a unit says so instead of looking bare. */
export function Quantity({ value, unit }: { readonly value: string | null; readonly unit: string | null }) {
  return (
    <span className="quantity">
      <span className="figure">{value ?? en.quantity.noValue}</span>
      {unit === null ? <span className="help">{en.quantity.noUnit}</span> : <span className="unit">{unit}</span>}
    </span>
  );
}
