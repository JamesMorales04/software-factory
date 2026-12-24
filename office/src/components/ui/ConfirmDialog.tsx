import * as Dialog from "@radix-ui/react-dialog";
import type { ReactNode } from "react";
import { Button } from "./Button";

/**
 * Reusable destructive-action confirmation dialog. Radix owns focus trapping,
 * escape handling and the accessible dialog name/description.
 */
export function ConfirmDialog({
  open,
  onOpenChange,
  title,
  description,
  confirmLabel,
  cancelLabel,
  busy = false,
  onConfirm,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description: ReactNode;
  confirmLabel: string;
  cancelLabel: string;
  busy?: boolean;
  onConfirm: () => void;
}) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="command-overlay" />
        <Dialog.Content className="command-dialog ui-confirm-dialog">
          <Dialog.Title className="ui-confirm-dialog-title">
            {title}
          </Dialog.Title>
          <Dialog.Description className="muted ui-confirm-dialog-description">
            {description}
          </Dialog.Description>
          <div className="row ui-confirm-dialog-actions">
            <Button
              variant="danger"
              busy={busy}
              disabled={busy}
              onClick={onConfirm}
            >
              {confirmLabel}
            </Button>
            <Button
              variant="secondary"
              disabled={busy}
              onClick={() => onOpenChange(false)}
            >
              {cancelLabel}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
