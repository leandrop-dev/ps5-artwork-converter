export function $<T extends HTMLElement = HTMLElement>(selector: string, root: ParentNode = document): T {
  const element = root.querySelector<T>(selector);
  if (!element) throw new Error(`missing element ${selector}`);
  return element;
}

export function setStatus(element: HTMLElement, message: string, isError = false) {
  element.textContent = message;
  element.classList.toggle("error", isError);
}
