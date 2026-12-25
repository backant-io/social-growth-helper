import { useRepeatQuestion } from "../lib/askRepeat";
import { btn, btnPrimary, Modal } from "./ui";

export function RepeatQuestionModal() {
  const question = useRepeatQuestion();
  if (!question) return null;
  return (
    <Modal
      title="Post this again?"
      onClose={() => question.answer(false)}
      actions={
        <>
          <button type="button" className={btn} onClick={() => question.answer(false)}>
            Do not post
          </button>
          <button type="button" className={btnPrimary} onClick={() => question.answer(true)}>
            Post again
          </button>
        </>
      }
    >
      <p className="text-sm">{question.text}</p>
    </Modal>
  );
}
