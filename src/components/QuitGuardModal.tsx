import { btn, btnDanger, Modal } from "./ui";

interface Props {
  jobs: string[];
  onCancel: () => void;
  onQuit: () => void;
}

export function QuitGuardModal({ jobs, onCancel, onQuit }: Props) {
  return (
    <Modal
      title="Work is still running"
      onClose={onCancel}
      actions={
        <>
          <button type="button" data-autofocus className={btn} onClick={onCancel}>
            Keep working
          </button>
          <button type="button" className={btnDanger} onClick={onQuit}>
            Stop and quit
          </button>
        </>
      }
    >
      <p className="text-sm">These jobs stop, and the X window closes:</p>
      <ul className="mt-2 list-disc pl-5 text-sm">
        {jobs.map((job) => (
          <li key={job}>{job}</li>
        ))}
      </ul>
    </Modal>
  );
}
