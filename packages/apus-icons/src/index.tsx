import { Image, type ImageProps } from "@apus/runtime";

export interface IconProps {
  size?: number;
  color?: string;
  class?: ImageProps["class"];
}

function svg(body: string, color = "#1f2937") {
  const stroke = color.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");
  const markup = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="${stroke}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${body}</svg>`;
  return "data:image/svg+xml," + encodeURIComponent(markup);
}

function icon(body: string) {
  return function Icon(props: IconProps = {}) {
    return <Image src={svg(body, props.color)} class={props.class}
      style={{ width: props.size ?? 24, height: props.size ?? 24 }} />;
  };
}

export const Search = icon('<circle cx="10.5" cy="10.5" r="7"/><path d="M16 16L21 21"/>');
export const Plus = icon('<path d="M5 12H19M12 5V19"/>');
export const Settings = icon(
  '<path d="M10 2H14L15 5L17 6L20 5L22 9L20 11V13L22 15L20 19L17 18L15 19L14 22H10L9 19L7 18L4 19L2 15L4 13V11L2 9L4 5L7 6L9 5Z"/>' +
  '<circle cx="12" cy="12" r="3.5"/>',
);
export const Trash = icon('<path d="M3 6H21M9 6V3H15V6M5 6L6 21H18L19 6M10 10V17M14 10V17"/>');
export const Check = icon('<path d="M4 12L10 18L20 6"/>');
export const Folder = icon('<path d="M3 5H10L13 8H21V19H3Z"/>');
export const ArrowRight = icon('<path d="M4 12H20M13 5L20 12L13 19"/>');
