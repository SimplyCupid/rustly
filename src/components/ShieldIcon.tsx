import shieldPng from "../assets/shield.png";

interface ShieldIconProps {
  size?: number;
  color?: string;
  style?: React.CSSProperties;
}

/** Renders the user's custom shield icon tinted cleanly to match the active theme color. */
export function ShieldIcon({
  size = 15,
  color = "currentColor",
  style,
}: ShieldIconProps) {
  return (
    <span
      aria-hidden="true"
      style={{
        display: "inline-block",
        width: size,
        height: size,
        flexShrink: 0,
        backgroundColor: color,
        WebkitMaskImage: `url(${shieldPng})`,
        maskImage: `url(${shieldPng})`,
        WebkitMaskSize: "contain",
        maskSize: "contain",
        WebkitMaskRepeat: "no-repeat",
        maskRepeat: "no-repeat",
        WebkitMaskPosition: "center",
        maskPosition: "center",
        ...style,
      }}
    />
  );
}
