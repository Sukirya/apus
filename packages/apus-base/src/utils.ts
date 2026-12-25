import type { ElementRef, RefProp } from "@apus/runtime";

export function assignRef(ref: RefProp | undefined, handle: ElementRef | null): void {
  if (!ref) return;
  if (typeof ref === "function") {
    ref(handle);
  } else {
    ref.current = handle;
  }
}

export function mergeRef(
  store: (handle: ElementRef | null) => void,
  userRef?: RefProp
): (handle: ElementRef | null) => void {
  return (handle) => {
    store(handle);
    assignRef(userRef, handle);
  };
}
