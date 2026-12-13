import { useEffect, useMemo, useState } from 'react'
import { getAccountRegistry, getProviders, saveScope } from '../api'
import { userGesture } from '../historyapi'
import { primaryAccount } from '../accountidentity'
import { useAppRead, useAppValuesVersion } from '../appfeed'
import { historyEnabled, historyUndo } from '../historyregistry'
import { useOrgHireProviders } from '../orghire'
import type { ToastFn } from '../types'
import { SpawnChips } from './cards'
import { TierChip } from './identity'
import { ConfirmModal } from './modals'
import { PickerPopover } from './pickerpopover'
import { staffingOptions, type StaffingOptions, type StaffingTier } from './staffingoptions'
import { ALL_TIER_SEAT, hireOf, providerOf, TIER_LETTER, tierLabel,
  providersWithAccounts, type CanvasNode, type OpFn } from './shared'

/** Staffing supplies eligible managed accounts separately from the native login.
 * Prefer native when usable; a spent native reading cannot hide a usable tier. */
function modelAccount(row: StaffingTier): string | null {
  const provider=providerOf(row.tier),primary=primaryAccount(provider)
  if(row.default_ok===true&&row.native_ok!==false)return primary
  return row.accounts.find(account=>account&&account.provider===provider
    &&account.ambient!==true&&!account.limit_warning&&typeof account.value==='string'&&account.value.trim()
    &&account.value!==primary)?.value??null
}

/** A chip applies latest with a usable account; detailed choices stay in settings. */
export function DeskModelButton({node, slug, op, toast}: {
  node: CanvasNode; slug: string; op: OpFn; toast: ToastFn
}) {
  const providers = useAppRead('providers', getProviders)
  const accounts = useAppRead('accounts', getAccountRegistry)
  const orgProviders = useOrgHireProviders(slug)
  // availability follows the feed's VALUES (accounts, usage), not every organization frame (4.8.1 perf fix 2)
  const feedVersion = useAppValuesVersion()
  const [availability,setAvailability] = useState<{slug:string;value:StaffingOptions}|null>(null)
  // Warm on mount/feed, never defer the first availability request to a click.
  useEffect(()=>{
    let active=true
    void staffingOptions(slug).then(value=>{if(active)setAvailability({slug,value})}).catch(()=>{})
    return()=>{active=false}
  },[slug,providers,feedVersion])
  const hires=useMemo(()=>{
    const entries=providersWithAccounts(providers?.providers??[],accounts?.accounts)
    const of=(id:string)=>hireOf(entries.find(p=>p.id===id),
      providers?.checking===false&&['claude','openai','google'].includes(id),orgProviders?.has(id))
    return{claudeHire:of('claude'),codexHire:of('openai'),antigravityHire:of('google'),
      museHire:of('muse'),openrouterHire:of('openrouter'),langserverHire:of('langserver')}
  },[providers,orgProviders,accounts])
  const [anchor,setAnchor]=useState<HTMLElement|null>(null)
  const [confirmTier,setConfirmTier]=useState<string|null>(null)
  const [saving,setSaving]=useState(false)
  const close=()=>{if(!saving){setAnchor(null);setConfirmTier(null)}}
  useEffect(()=>{setAnchor(null);setConfirmTier(null)},[slug,node.id,node.generation,node.state])
  const snapshot=availability?.slug===slug?availability.value:null
  const rows:StaffingTier[]=Array.isArray(snapshot?.tiers)?snapshot.tiers.filter(row=>
    row&&typeof row.tier==='string'&&Array.isArray(row.accounts)
    &&(modelAccount(row)!==null||row.tier===node.tier)):[]
  const accountDetail=(tier:string)=>{
    const row=rows.find(row=>row.tier===tier),account=row?modelAccount(row):null
    return account&&account!==primaryAccount(providerOf(tier))?`account ${account}`:''
  }
  const apply=async(tier:string)=>{
    const changedTier=tier!==node.tier
    const cancelModel=!changedTier&&!!node.pending_switch
    const row=rows.find(row=>row.tier===tier)
    if(saving||!row)return
    if(!changedTier&&!cancelModel){close();return}
    const account=modelAccount(row)
    if(changedTier&&account===null)return
    const switchStep={op:'switch_model',node:node.id,tier,
      ...(changedTier?{account}:{})}
    const scope={model_version:''}
    const outcomeToast=(res:Record<string,unknown>|undefined,queued:boolean)=>{
      if(cancelModel)return `${node.id}: model change cancelled`
      if(queued)return `${node.id}: model change queued for next turn`
      if(res?.switched===true&&res?.resumed===true&&typeof res.account==='string'){
        return `${node.id} continues on ${res.account}`
          +(res.state==='continued'?' — freeze released and work resumed':'')
          +(res.cache_namespace_changed===true?' (new prompt-cache namespace)':'')
      }
      return `Model choice saved for ${node.id}`
    }
    setSaving(true)
    try{
      let queued=node.busy===true
      if(historyEnabled(slug)){
        const steps:Record<string,unknown>[]=[switchStep]
        if(changedTier)steps.push({op:'scope',node:node.id,...scope})
        const result=await userGesture(slug,steps,`Model: ${node.id}`)
        const first=result.results?.[0]
        const reported=first?.queued
        queued=typeof reported==='boolean'?reported:queued
        toast([outcomeToast(first,queued)],historyUndo(slug,result))
      }else{
        const result=await op(switchStep)
        queued=typeof result?.queued==='boolean'?result.queued:queued
        if(changedTier)await saveScope(slug,node.id,scope)
        toast([outcomeToast(result,queued)])
      }
      setAnchor(null);setConfirmTier(null)
    }catch(error){toast([`error: ${(error as Error).message}`]);setConfirmTier(null)}
    finally{setSaving(false)}
  }
  const pick=(tier:string)=>{
    if(saving||!rows.some(row=>row.tier===tier))return
    if(tier!==node.tier&&providerOf(tier)!==providerOf(node.tier??''))setConfirmTier(tier)
    else void apply(tier)
  }
  if(node.state!=='live'||!node.tier)return <TierChip tier={node.tier} agentName={node.id}/>
  return <>
    <button type="button" className={'tier letter-chip desk-model-button t-'+node.tier}
      aria-label={`Change model for ${node.id}`} title={`Change ${node.id}'s model`}
      aria-haspopup="dialog" aria-expanded={!!anchor} disabled={saving}
      onClick={event=>{event.stopPropagation();if(anchor)close();else setAnchor(event.currentTarget)}}>
      {TIER_LETTER[node.tier]??node.tier.slice(0,1).toUpperCase()}
    </button>
    {anchor&&!confirmTier&&<PickerPopover anchor={anchor} onClose={close} kind="model"
      label="Change agent model" className="desk-model-picker" focusFirst>
      <SpawnChips soleHire selected={node.pending_switch?.tier??node.tier} seats={{...ALL_TIER_SEAT,...Object.fromEntries(rows.map(row=>[row.tier,row.seat]))}}
        tokenTitle={tier=>`Change model to ${tierLabel(tier)}`+(accountDetail(tier)?` · ${accountDetail(tier)}`:'')}
        allowedTiers={rows.map(r=>r.tier)} onSpawn={pick} {...hires}/>
      {!rows.length&&<p role="status">{snapshot?.errors?.join('; ')||'No eligible models available'}</p>}
    </PickerPopover>}
    {confirmTier&&<ConfirmModal title={`switch ${node.id} to ${tierLabel(confirmTier)}?`}
      body={(node.busy?'The current turn keeps its model. This change is queued until the turn ends and applies from the next turn. ':'')
        +'Switching providers resets the conversation. The current generation is archived in lineage; scratch files, breadcrumbs and mail survive.'
        +(accountDetail(confirmTier)?` This choice uses ${accountDetail(confirmTier)}.`:'')}
      confirmLabel={`switch to ${tierLabel(confirmTier)} and reset the conversation`}
      onConfirm={()=>apply(confirmTier)} confirmDisabled={saving} close={close}/>}
  </>
}
