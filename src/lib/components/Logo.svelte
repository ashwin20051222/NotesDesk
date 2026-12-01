<script lang="ts">
  /** The NotesDesk brand mark rendered crisply in both light and dark themes. */
  import notesdeskMark from '../assets/notesdesk-mark.png';

  let { size = 20, class: klass = '' }: { size?: number; class?: string } = $props();
</script>

<img
  class="logo {klass}"
  src={notesdeskMark}
  width={size}
  height={size}
  alt=""
  aria-hidden="true"
  draggable="false"
/>

<style>
  .logo {
    display: block;
    object-fit: contain;
    flex: none;
    border-radius: 22%;
  }
  :global(:root[data-theme='dark']) .logo {
    background: rgba(255, 255, 255, 0.9);
    padding: 1px;
  }
</style>
