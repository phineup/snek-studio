// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Small compositions of the UI components that several pages share.

import { cn } from "cn";
import { useId, useState, type ComponentProps, type ReactNode } from "react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Checkbox } from "@/components/ui/checkbox";
import { Field, FieldDescription, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";

export function Page({ title, actions, children }: { title: ReactNode; actions?: ReactNode; children: ReactNode }) {
  return (
    <div className="flex w-full max-w-[1400px] flex-col gap-4">
      <Row>
        <h1 className="text-xl font-semibold">{title}</h1>
        <span className="flex-1" />
        {actions}
      </Row>
      {children}
    </div>
  );
}

export function Row({ className, ...props }: ComponentProps<"div">) {
  return <div className={cn("flex flex-wrap items-center gap-2.5", className)} {...props} />;
}

/** A card with a title row. */
export function Section({ title, extra, children }: { title?: ReactNode; extra?: ReactNode; children?: ReactNode }) {
  return (
    <Card size="sm">
      {title && (
        <CardHeader className="flex flex-wrap items-center gap-2.5">
          <CardTitle>{title}</CardTitle>
          {extra}
        </CardHeader>
      )}
      {children && <CardContent className="flex flex-col gap-3">{children}</CardContent>}
    </Card>
  );
}

export function Muted({ className, ...props }: ComponentProps<"span">) {
  return <span className={cn("text-xs text-muted-foreground", className)} {...props} />;
}

const TONE = {
  error: "border-destructive/50 text-destructive",
  warning: "border-amber-500/60",
  ok: "border-emerald-600/60",
};

export function Notice({ tone, role = tone === "error" ? "alert" : "status", children }: { tone: keyof typeof TONE; role?: string; children: ReactNode }) {
  return (
    <Alert role={role} className={TONE[tone]}>
      <AlertDescription className="text-inherit">{children}</AlertDescription>
    </Alert>
  );
}

/** Label and value pairs. */
export function KeyValues({ items }: { items: [string, ReactNode][] }) {
  return (
    <dl className="grid grid-cols-[150px_1fr] gap-x-4 gap-y-1 text-sm">
      {items.map(([k, v]) => (
        <div key={k} className="contents">
          <dt className="text-muted-foreground">{k}</dt>
          <dd>{v}</dd>
        </div>
      ))}
    </dl>
  );
}

const STATUS: Record<string, string> = {
  running: "border-blue-600/60 text-blue-700 dark:text-blue-300",
  succeeded: "border-emerald-600/60 text-emerald-700 dark:text-emerald-300",
  ok: "border-emerald-600/60 text-emerald-700 dark:text-emerald-300",
  failed: "border-destructive/60 text-destructive",
  error: "border-destructive/60 text-destructive",
  lost: "border-amber-600/60 text-amber-800 dark:text-amber-300",
  cancelled: "border-amber-600/60 text-amber-800 dark:text-amber-300",
  warning: "border-amber-600/60 text-amber-800 dark:text-amber-300",
};

export function StateBadge({ state, children }: { state: string; children?: ReactNode }) {
  return (
    <Badge variant="outline" data-state={state} className={STATUS[state] ?? "border-dashed text-muted-foreground"}>
      {children ?? state}
    </Badge>
  );
}

export function StatusBadge({ status, notImplemented }: { status: string; notImplemented?: boolean }) {
  return notImplemented ? <StateBadge state="not-implemented">not available yet</StateBadge> : <StateBadge state={status} />;
}

interface TextFieldProps extends Omit<ComponentProps<typeof Input>, "id"> {
  label: string;
  description?: ReactNode;
}

export function TextField({ label, description, ...props }: TextFieldProps) {
  const id = useId();
  return (
    <Field>
      <FieldLabel htmlFor={id}>{label}</FieldLabel>
      <Input id={id} {...props} />
      {description && <FieldDescription className="text-xs">{description}</FieldDescription>}
    </Field>
  );
}

export function CheckField({ label, checked, disabled, onChange }: { label: ReactNode; checked: boolean; disabled?: boolean; onChange: (v: boolean) => void }) {
  const id = useId();
  return (
    <Field orientation="horizontal" className="w-auto">
      <Checkbox id={id} checked={checked} disabled={disabled} onCheckedChange={(v) => onChange(v === true)} />
      <FieldLabel htmlFor={id} className="font-normal">
        {label}
      </FieldLabel>
    </Field>
  );
}

export interface Option {
  value: string;
  label: string;
}

interface SelectFieldProps {
  label: string;
  /** Null shows the placeholder. */
  value: string | null;
  options: Option[];
  placeholder?: string;
  disabled?: boolean;
  inline?: boolean;
  onChange: (value: string) => void;
}

export function SelectField({ label, value, options, placeholder, disabled, inline, onChange }: SelectFieldProps) {
  const id = useId();
  return (
    <Field orientation={inline ? "horizontal" : "vertical"} className={inline ? "w-auto" : undefined}>
      <FieldLabel htmlFor={id}>{label}</FieldLabel>
      <Select
        items={options}
        value={value}
        placeholder={placeholder}
        disabled={disabled}
        onValueChange={(v) => {
          if (typeof v === "string") onChange(v);
        }}
      >
        <SelectTrigger id={id} aria-label={label}>
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {options.map((o) => (
            <SelectItem key={o.value} value={o.value}>
              {o.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </Field>
  );
}

interface ConfirmProps {
  title: string;
  description: string;
  action: string;
  destructive?: boolean;
  onConfirm: () => void;
}

export function ConfirmDialog({ open, onClose, title, description, action, destructive, onConfirm }: ConfirmProps & { open: boolean; onClose: () => void }) {
  return (
    <AlertDialog open={open} onOpenChange={(o) => !o && onClose()}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{title}</AlertDialogTitle>
          <AlertDialogDescription>{description}</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>Keep as is</AlertDialogCancel>
          <AlertDialogAction
            variant={destructive ? "destructive" : "default"}
            data-agent-confirm={description}
            onClick={() => {
              onClose();
              onConfirm();
            }}
          >
            {action}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

/** A button whose action runs only after a confirmation. */
export function ConfirmButton({ children, title, description, action, destructive, onConfirm, ...button }: ConfirmProps & Omit<ComponentProps<typeof Button>, "title" | "onClick" | "action">) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button variant={destructive ? "destructive" : "outline"} {...button} onClick={() => setOpen(true)}>
        {children}
      </Button>
      <ConfirmDialog {...{ open, title, description, action, destructive, onConfirm }} onClose={() => setOpen(false)} />
    </>
  );
}
