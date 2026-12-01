/** Maps structured Web-mode extraction error codes to concise user messages. */

export interface FormattedWebError {
  message: string;
  showDiagnostics: boolean;
}

const KNOWN_ERRORS: Record<string, FormattedWebError> = {
  no_finished_reply: {
    message: 'No finished assistant reply found yet. Wait for the response to finish or select text.',
    showDiagnostics: true,
  },
  still_streaming: {
    message: 'The assistant is still generating this reply. Wait until it finishes, then try again.',
    showDiagnostics: false,
  },
  empty_reply: {
    message: 'The reply looks empty after removing site controls.',
    showDiagnostics: true,
  },
  no_selection: {
    message: 'Highlight some text inside the AI reply first, or click Add last reply.',
    showDiagnostics: false,
  },
  no_images_in_reply: {
    message: 'No images were found in the last reply. Right-click an image and Copy image, then try Add image.',
    showDiagnostics: false,
  },
  image_fetch_failed: {
    message: "Couldn't read this image from the page. Right-click the image, choose Copy image, and click Add image.",
    showDiagnostics: true,
  },
  not_on_provider_page: {
    message: 'Open and sign in to a chat thread first, then try again.',
    showDiagnostics: false,
  },
  webview_not_open: {
    message: 'The Web view is still loading. Wait a moment and try again.',
    showDiagnostics: false,
  },
  extraction_timed_out: {
    message: 'Reading the page timed out. Reload the tab if the site stopped responding.',
    showDiagnostics: true,
  },
  composer_not_found: {
    message: "Couldn't find the chat input box on this page. Use Copy note for AI and paste manually.",
    showDiagnostics: true,
  },
  composer_fill_failed: {
    message: "Couldn't paste into the chat box directly. Use Copy note for AI and paste manually.",
    showDiagnostics: true,
  },
  clipboard_empty: {
    message: 'Copy an image or reply text to the clipboard first, or generate an image in the reply.',
    showDiagnostics: false,
  },
};

export function formatWebExtractError(
  errorCode: string | null | undefined,
  fallbackDetail?: string | null,
): FormattedWebError {
  if (errorCode && KNOWN_ERRORS[errorCode]) {
    return KNOWN_ERRORS[errorCode];
  }
  const cleanDetail = (fallbackDetail || '').trim();
  return {
    message: cleanDetail || 'Could not read content from the Web view.',
    showDiagnostics: true,
  };
}

