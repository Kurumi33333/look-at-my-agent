import * as React from "react";
import { cn } from "@/lib/utils";

export function Button({ className, variant = "default", ...props }: React.ButtonHTMLAttributes<HTMLButtonElement> & { variant?: "default" | "outline" }) {
  const base = "inline-flex items-center justify-center rounded-md text-[13px] font-medium h-8 px-3 transition-colors disabled:opacity-50";
  return (
    <button
      className={cn(
        base,
        variant === "default" ? "bg-action text-white hover:bg-action/90" : "border border-stroke bg-surface text-ink hover:bg-black/5",
        className,
      )}
      {...props}
    />
  );
}

export function Switch({ checked, onCheckedChange, label }: { checked: boolean; onCheckedChange: (v: boolean) => void; label: string }) {
  return (
    <button
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={() => onCheckedChange(!checked)}
      className={cn("relative h-5 w-[34px] rounded-full transition-colors", checked ? "bg-action" : "bg-black/25")}
    >
      <span className={cn("absolute top-[3px] h-3.5 w-3.5 rounded-full bg-white transition-transform", checked ? "translate-x-[17px]" : "translate-x-[3px]")} />
    </button>
  );
}

export function Card({ className, ...props }: React.HTMLAttributes<HTMLDivElement>) {
  return <div className={cn("rounded-lg border border-stroke bg-surface", className)} {...props} />;
}
