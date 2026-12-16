"""mix.py - the desk: one line per track, and the master."""
TRACKS=dict(
  pluck='duck=0.35 duck_from=tune duck_hold=0.35 duck_release=0.3 duck_attack=0.02 string=pluck str_pos=0.17 str_hard=0.6 str_decay=1.7 str_damp=0.7 str_stiff=0.00012 str_mute=0.25 pan=-0.38 reverb_send=0.22 eq_low=-6 eq_low_freq=150',
  mallet='duck=0.35 duck_from=tune duck_hold=0.35 duck_release=0.3 duck_attack=0.02 modal=bar modal_hard=0.45 modal_decay=0.7 modal_spread=0.35 pan=0.36 reverb_send=0.25',
  high='string=pluck str_pos=0.09 str_hard=0.9 str_decay=1.1 str_damp=0.5 str_mute=0.1 pan=0.62 reverb_send=0.35',
  solo='string=pluck str_pos=0.21 str_hard=0.45 str_decay=4.5 str_damp=0.6 str_mute=0.3 pan=-0.22 reverb_send=0.4',
  solo2='string=pluck str_pos=0.15 str_hard=0.55 str_decay=4 str_damp=0.6 str_mute=0.3 pan=0.28 reverb_send=0.45',
  bass='patch=nc-bass reverb_send=0.03 glide_from=any',
  drone='string=bow str_pressure=0.5 str_pos=0.12 str_decay=5 attack=0.8 release=1.2 reverb_send=0.3',
  tenor='string=pluck str_pos=0.24 str_hard=0.35 str_decay=3.5 str_damp=0.9 str_mute=0.35 pan=0.1 reverb_send=0.3',
  glint='modal=glass modal_hard=0.5 modal_decay=0.8 modal_spread=0.6 pan=0 reverb_send=0.5',
  voice='patch=glasslead reverb_send=0.35 pan=-0.08 glide_from=any',
  wing0='duck=0.35 duck_from=tune duck_hold=0.35 duck_release=0.3 duck_attack=0.02 string=pluck str_pos=0.13 str_hard=0.6 str_decay=1.6 str_damp=0.6 str_mute=0.1 pan=-0.6 reverb_send=0.4',
  wing1='duck=0.35 duck_from=tune duck_hold=0.35 duck_release=0.3 duck_attack=0.02 modal=glass modal_hard=0.65 modal_bright=0.3 modal_decay=0.4 modal_spread=0.7 pan=0.6 reverb_send=0.4',
  tune='patch=ember eq_low=-4 eq_low_freq=250 eq_high=5 eq_high_freq=5000 reverb_send=0.3',
  bells='modal=bell modal_bright=0.1 modal_decay=0.7 modal_spread=0.5 reverb_send=0.4',
  ctr='duck=0.35 duck_from=tune duck_hold=0.35 duck_release=0.3 duck_attack=0.02 patch=glasslead pan=0.25 reverb_send=0.3 glide_from=any',
  head='string=pluck str_pos=0.24 str_hard=0.4 str_decay=4 str_damp=0.8 str_mute=0.3 reverb_send=0.35',
  pad='duck=0.35 duck_from=tune duck_hold=0.35 duck_release=0.3 duck_attack=0.02 patch=aurora eq_low=-5 eq_low_freq=260 eq_high=4 eq_high_freq=7000 reverb_send=0.3',
  batten='modal=beam modal_hard=0.4 modal_spread=0.1 eq_low=-9 eq_low_freq=150 reverb_send=0.03',
  shed='modal=stick modal_excite=1 modal_burst=0.004 modal_diffuse=0.2 modal_hard=0.5 modal_spread=0.6 eq_low=-18 eq_low_freq=500 reverb_send=0.04',
  whirr='patch=init eq_low=-18 eq_low_freq=900 reverb_send=0.05',
  kick='kit=909',  hat='kit=909 pan=0.12',  clap='kit=909 reverb_send=0.15')
def glide(at,*knots):
    """a knob's lane through (bar, value), straight in dB between them. An audition starts inside it: what lies before is left out"""
    k=[(at(b),v) for b,v in knots]; k=k[max([i for i,(t,_) in enumerate(k) if t<=0],default=0):]
    return ' '.join([f'{k[0][1]}']+([f'R:{k[0][0]:.4f}'] if k[0][0]>0 else [])+[f'{v}:{t-s:.4f}@exp' for (s,_),(t,v) in zip(k,k[1:])])
LANES=dict(
 whirr=dict(osc1_level=0,noise_osc=1,noise_mode=1,noise_cutoff=5200,noise_res=.22,cutoff=20000,attack=.03,decay=.06,sustain=.3,release=.04),
 hat=dict(hh_level=lambda at:glide(at,(5,2.03),(9,1.838),(16,1.498),(17,3.143),(25,3.156),(32.9,2.738),(33,2.147),(35,2.493),(49,4.437),(54,2.841),(55,2.988),(63,2.351),(71,2.323)),hh_metal=.5,ch_decay=.28,oh_decay=.32,hh_tune=.55),
 clap=dict(sd_level=.8,rs_level=1.2,cp_level=1.1,cp_decay=.12,sd_snappy=.75,sd_tune=.6),
 tune=dict(cutoff=2300,attack=.018,filter_attack=.05,filter_env=1.1,filter_sustain=.8,release=.5,hpf=16),
 kick=dict(bd_tune=.16,bd_decay=.42,bd_attack=.35,bd_drive=.2),
 bass=dict(cutoff=430,resonance=.4),
 # like tune, these play patches with a high-pass of their own; the film was mixed with it open
 pad=dict(hpf=16),voice=dict(hpf=16),ctr=dict(hpf=16),
)
# the loom's own wood, tuned: a beam whose modes are octaves and fifths of its note, a stick that only clicks. ratio:t60:gain
BODIES='''modes beam 1:0.09:1 2:0.06:0.55 3:0.045:0.3 4:0.03:0.2 6:0.02:0.12
modes stick 1:0.022:1 2:0.016:0.7 3:0.012:0.5 5:0.008:0.4
'''
def globals_(at): return BODIES+'''automate reverb_wet
0.3
automate reverb_decay
0.74
automate reverb_tone
6500
automate reverb_pre
0.018
automate reverb_lowcut
220
'''
MASTER=1.0
import json,os
_g=os.path.join(os.path.dirname(os.path.abspath(__file__)),'gains.json')
GAIN={k:.3 for k in TRACKS}
if os.path.exists(_g): GAIN.update(json.load(open(_g)))
# where each voice should sit, K-weighted loudness alone over the named bars (balance.py turns this into gains.json)
TARGET=dict(pluck=(57,58,-29),mallet=(57,58,-30),high=(57,58,-29.5),bass=(57,58,-21.5),wing0=(57,58,-30),wing1=(57,58,-31),tune=(57,58,-19),bells=(57,58,-25),
 ctr=(57,58,-29),pad=(57,58,-31),batten=(57,58,-31),shed=(57,58,-40),whirr=(57,58,-41),kick=(57,58,-20.5),hat=(57,58,-28),clap=(57,58,-28),
 voice=(25,26.5,-24),glint=(25,26.5,-31),tenor=(3,5,-26),solo=(39,40.5,-25),solo2=(39,40.5,-28),drone=(37,39,-33),head=(71,72.5,-26))
BOUNCE=os.environ.get('PATINA',os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))),'target/fast/examples/bounce'))
