; ProTracker's own replay routine, played without sound (IMP-033).
;
; The routine is ProTracker 2.1A's vertical-blank replay, as ProTracker's own
; disk ships it; the test cuts it out of that source at run time and
; assembles it here as replay.s, with its writes to Paula's registers and the
; filter's port sent instead to `shadow` — and the loop registers, which it
; writes after a note starts, to `loopshadow`, so a note's start and its loop
; can both be read. That is all it is changed by. This calls it once a tick,
; TICKS times, clearing each channel's start register first, and after each
; call logs what it told Paula.
;
; Each tick's record, 68 bytes, big-endian as the 68000 writes it:
;   DMACON as last written this tick (0 if not written), a word;
;   the filter port's byte, and a byte of padding;
;   then for each of the four channels:
;     where a note started this tick, from the module's first byte, long —
;       $FFFFFFFF if none did;
;     how long it plays, in words, word;
;     the period register, word; the volume register, word;
;     the loop's start, from the module's first byte (0 for none), long;
;     the loop's length in words, word.
;
; A wrapper defines TICKS, `outname` (where the log goes) and `mt_data` (the
; module), and includes this file.

	section	code,code

start:
	movem.l	d2-d7/a2-a6,-(sp)
	bsr	mt_init
	move.l	#log,logat
	move.l	#TICKS,ticksleft
.tick:
	clr.w	shadow+$96
	clr.l	shadow+$a0
	clr.l	shadow+$b0
	clr.l	shadow+$c0
	clr.l	shadow+$d0
	bsr	mt_music
	move.l	logat,a4
	move.w	shadow+$96,(a4)+
	move.b	shadow+$200,(a4)+
	clr.b	(a4)+
	lea	shadow+$a0,a0
	lea	loopshadow+$a0,a1
	moveq	#3,d6
.channel:
	move.l	(a0),d0			; where a note started
	beq.s	.none
	sub.l	#mt_data,d0
	bra.s	.started
.none:
	moveq	#-1,d0
.started:
	move.l	d0,(a4)+
	move.w	4(a0),(a4)+		; its length
	move.w	6(a0),(a4)+		; period
	move.w	8(a0),(a4)+		; volume
	move.l	(a1),d0			; the loop
	beq.s	.noloop
	sub.l	#mt_data,d0
.noloop:
	move.l	d0,(a4)+
	move.w	4(a1),(a4)+
	lea	16(a0),a0
	lea	16(a1),a1
	dbra	d6,.channel
	move.l	a4,logat
	subq.l	#1,ticksleft
	bne	.tick

	move.l	4.w,a6
	lea	dosname(pc),a1
	moveq	#0,d0
	jsr	-552(a6)		; OpenLibrary
	tst.l	d0
	beq.s	.out
	move.l	d0,a5
	move.l	a5,a6
	move.l	#outname,d1
	move.l	#1006,d2		; MODE_NEWFILE
	jsr	-30(a6)			; Open
	move.l	d0,d5
	beq.s	.close
	move.l	d5,d1
	move.l	#log,d2
	move.l	logat,d3
	sub.l	#log,d3
	jsr	-48(a6)			; Write
	move.l	d5,d1
	jsr	-36(a6)			; Close
.close:
	move.l	a5,a1
	move.l	4.w,a6
	jsr	-414(a6)		; CloseLibrary
.out:
	movem.l	(sp)+,d2-d7/a2-a6
	moveq	#0,d0
	rts

dosname:
	dc.b	"dos.library",0
	even

	include	"replay.s"

	section	variables,bss
logat:	ds.l	1
ticksleft:
	ds.l	1
shadow:	ds.b	$204
loopshadow:
	ds.b	$e0
log:	ds.b	TICKS*68
