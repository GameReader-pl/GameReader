export function debounce<Args extends unknown[]>(
  fn: (...args: Args) => void,
  wait: number,
): { call: (...args: Args) => void; flush: () => void; cancel: () => void } {
  let timer: ReturnType<typeof setTimeout> | null = null;
  let pending: Args | null = null;

  const fire = (args: Args) => {
    pending = null;
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
    fn(...args);
  };

  return {
    call(...args: Args) {
      pending = args;
      if (timer !== null) clearTimeout(timer);
      timer = setTimeout(() => fire(args), wait);
    },
    flush() {
      if (pending !== null) fire(pending);
    },
    cancel() {
      if (timer !== null) clearTimeout(timer);
      timer = null;
      pending = null;
    },
  };
}
