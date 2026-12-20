type Option<T extends string> = { value: T; label: string; hint?: string };

type Props<T extends string> = {
  legend: string;
  name: string;
  value: T;
  options: Option<T>[];
  onChange: (v: T) => void;
  disabled?: boolean;
  stacked?: boolean;
};

/** A labelled group of radio buttons styled as a segmented control or a list. */
export function Choice<T extends string>({ legend, name, value, options, onChange, disabled, stacked }: Props<T>) {
  const current = options.find((o) => o.value === value);
  return (
    <fieldset className="choice" disabled={disabled}>
      <legend>{legend}</legend>
      <div className={stacked ? "choice__list" : "choice__segments"}>
        {options.map((o) => (
          <label key={o.value} className="choice__option">
            <input
              type="radio"
              name={name}
              value={o.value}
              checked={o.value === value}
              onChange={() => onChange(o.value)}
            />
            <span>{o.label}</span>
          </label>
        ))}
      </div>
      {current?.hint && <p className="choice__hint">{current.hint}</p>}
    </fieldset>
  );
}
