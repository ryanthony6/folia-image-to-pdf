import { useEffect, useState } from "react";

/** useState that remembers its value between app launches. */
export function useStoredState<T>(key: string, initial: T) {
  const [value, setValue] = useState<T>(() => {
    try {
      const raw = localStorage.getItem(`folia.${key}`);
      return raw === null ? initial : (JSON.parse(raw) as T);
    } catch {
      return initial; // damaged value: fall back instead of breaking startup
    }
  });
  useEffect(() => {
    localStorage.setItem(`folia.${key}`, JSON.stringify(value));
  }, [key, value]);
  return [value, setValue] as const;
}
